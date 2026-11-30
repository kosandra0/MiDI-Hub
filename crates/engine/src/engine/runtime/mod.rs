//! The running engine.
//!
//! Threads: device callbacks push into a bounded queue; one engine thread owns
//! all routing state (so per-source order is preserved without locks); each
//! open output has its own worker and bounded queue so a slow destination cannot
//! stall the others. Disk writes happen on the caller's thread.
mod activity;
mod core;
mod handle;
mod output;

pub use activity::SourceNotes;
pub use handle::{Engine, EngineOptions, ImportPreview, PortVerifier, Preview, PreviewInput};

use super::monitor::{Monitor, RowKind};
use super::stats::{Counters, Latency, LatencyRing};
use crate::config::Config;
use crate::core::{BackendStatus, Endpoint, MidiError};
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

pub const INGRESS_CAPACITY: usize = 8192;
pub const OUTPUT_CAPACITY: usize = 2048;
const MAX_ERRORS: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum EngineState {
    Starting,
    Ready,
    Degraded,
    Stopping,
    Stopped,
    Faulted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RouteState {
    Active,
    Disabled,
    Muted,
    Paused,
    /// An endpoint is missing or cannot be identified with confidence.
    Unresolved,
    /// A device could not be opened.
    Unavailable,
    /// Part of a loop the user has not acknowledged.
    Blocked,
    /// The flood / loop circuit breaker muted this route.
    Tripped,
    /// Running, but the last send failed.
    Degraded,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteCounters {
    pub sent: u64,
    pub filtered: u64,
    pub overflow: u64,
    pub failed: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteStatus {
    pub id: String,
    pub state: RouteState,
    pub detail: String,
    pub cyclic: bool,
    pub counters: RouteCounters,
    /// Present endpoints with the same name as a missing one, for the user to
    /// choose from. Never bound automatically.
    pub source_candidates: Vec<Endpoint>,
    pub destination_candidates: Vec<Endpoint>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EndpointStatus {
    #[serde(flatten)]
    pub endpoint: Endpoint,
    pub open: bool,
    pub muted: bool,
    pub listening: bool,
    pub messages: u64,
    pub last_activity_ms: Option<u64>,
    pub error: Option<MidiError>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorEntry {
    pub error: MidiError,
    /// Identical errors are grouped.
    pub count: u64,
    pub time_ms: u64,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QueueStats {
    pub ingress_capacity: usize,
    pub ingress_high_water: usize,
    pub output_capacity: usize,
    pub output_high_water: usize,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RecorderStatus {
    pub recording: bool,
    pub playing: bool,
    pub events: usize,
    pub duration_ms: u64,
    pub full: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub revision: u64,
    pub state: EngineState,
    pub paused: bool,
    pub uptime_ms: u64,
    pub endpoints: Vec<EndpointStatus>,
    pub routes: Vec<RouteStatus>,
    pub backends: Vec<BackendStatus>,
    pub counters: Counters,
    pub latency: Latency,
    pub route_latency: HashMap<String, Latency>,
    pub stages: StageTimings,
    pub outputs: Vec<OutputStats>,
    pub queues: QueueStats,
    pub errors: Vec<ErrorEntry>,
    pub recorder: RecorderStatus,
    pub active_notes: usize,
    pub virtual_provider: bool,
    /// Port ids currently published.
    pub published_ports: Vec<String>,
    pub config: Config,
    /// Set when settings could not be loaded normally.
    pub load_warning: Option<MidiError>,
    /// Missing devices that newly started programs can see but this one cannot;
    /// only restarting MIDI Hub makes Windows list them here.
    pub stale_devices: Vec<String>,
}

/// Where time goes inside MIDI Hub, each over the most recent samples.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StageTimings {
    /// From receipt until the routing thread picked the message up.
    pub ingress_wait: Latency,
    /// The routing thread's whole work on one incoming message.
    pub processing: Latency,
    /// Loop and flood protection for one route (one message in 16).
    pub guard: Latency,
    /// Filters and mappings for one route (one message in 16).
    pub filter_and_mapping: Latency,
}

#[derive(Default, Clone)]
pub(crate) struct StageRings {
    pub ingress_wait: LatencyRing<1024>,
    pub processing: LatencyRing<1024>,
    pub guard: LatencyRing<1024>,
    pub filter_and_mapping: LatencyRing<1024>,
}

/// How far an output is behind, judged only by its own queue.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Congestion {
    #[default]
    Normal,
    /// The next message has waited 20 ms, or 256 are queued.
    Elevated,
    /// The next message has waited 100 ms.
    Delayed,
    /// It has waited a second, or the queue is full and dropping.
    Critical,
}

impl Congestion {
    pub fn of(queued: usize, oldest_age_us: u64) -> Congestion {
        if oldest_age_us >= 1_000_000 || queued >= OUTPUT_CAPACITY {
            Congestion::Critical
        } else if oldest_age_us >= 100_000 {
            Congestion::Delayed
        } else if oldest_age_us >= 20_000 || queued >= 256 {
            Congestion::Elevated
        } else {
            Congestion::Normal
        }
    }
}

/// One output: its queue right now, and figures since MIDI Hub started.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputStats {
    pub endpoint: String,
    pub name: String,
    pub sends: u64,
    /// Driver calls that took longer than 5 ms.
    pub slow_sends: u64,
    pub dropped: u64,
    pub failed: u64,
    pub queue_high_water: usize,
    /// Messages waiting now, and the number at which new ones are dropped.
    pub queue_length: usize,
    pub queue_capacity: usize,
    /// How long the message being sent now has been due; zero when idle.
    pub oldest_age_us: u64,
    pub state: Congestion,
    /// Time between being queued (or becoming due) and the driver call.
    pub wait: Latency,
    /// Time spent inside the driver call.
    pub send: Latency,
}

#[derive(Default, Clone)]
pub(crate) struct OutputRings {
    pub sends: u64,
    pub slow_sends: u64,
    pub dropped: u64,
    pub failed: u64,
    pub queue_high_water: usize,
    pub wait: LatencyRing<512>,
    pub send: LatencyRing<512>,
}

#[derive(Default)]
pub(crate) struct TelemetryData {
    pub counters: Counters,
    pub latency: LatencyRing,
    pub route_latency: HashMap<String, LatencyRing>,
    pub stages: StageRings,
    /// By endpoint id.
    pub outputs: HashMap<String, OutputRings>,
    pub routes: HashMap<String, RouteCounters>,
    /// Keys of each open input, by endpoint id.
    pub keys: HashMap<String, activity::Keys>,
    /// Routes whose most recent send failed.
    pub failing: std::collections::HashSet<String>,
    pub errors: VecDeque<ErrorEntry>,
    pub revision: u64,
}

impl TelemetryData {
    /// Congestion figures of an output; allocates only the first time.
    pub fn output(&mut self, id: &str) -> &mut OutputRings {
        if !self.outputs.contains_key(id) {
            self.outputs.insert(id.to_string(), OutputRings::default());
        }
        self.outputs.get_mut(id).unwrap_or_else(|| unreachable!())
    }
    /// Counters of a route; allocates only the first time.
    pub fn route(&mut self, id: &str) -> &mut RouteCounters {
        if !self.routes.contains_key(id) {
            self.routes.insert(id.to_string(), RouteCounters::default());
        }
        self.routes.get_mut(id).unwrap_or_else(|| unreachable!())
    }
    pub fn latency_for(&mut self, id: &str, us: u64) {
        self.latency.push(us);
        match self.route_latency.get_mut(id) {
            Some(ring) => ring.push(us),
            None => self.route_latency.entry(id.to_string()).or_default().push(us),
        }
    }
}

/// THREAD_PRIORITY_HIGHEST.
static FORWARDING_PRIORITY: AtomicI32 = AtomicI32::new(2);

/// For benchmarks comparing Windows thread priorities (0 normal, 1 above
/// normal, 2 highest). The application never calls this.
#[doc(hidden)]
pub fn set_forwarding_priority(level: i32) {
    FORWARDING_PRIORITY.store(level.clamp(0, 2), Ordering::Relaxed);
}

/// The forwarding threads sleep until a message arrives, so a higher priority
/// costs other programs little but keeps routing timely on a busy PC.
pub(crate) fn raise_thread_priority() {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority};
        // SAFETY: changes only the calling thread, through its pseudo handle. A
        // refusal leaves normal priority, which still works.
        unsafe { SetThreadPriority(GetCurrentThread(), FORWARDING_PRIORITY.load(Ordering::Relaxed)) };
    }
}

pub(crate) type LogSink = Box<dyn Fn(&str) + Send + Sync>;

/// State shared between the engine thread and output workers.
pub(crate) struct Telemetry {
    pub output_high_water: AtomicUsize,
    data: Mutex<TelemetryData>,
    monitor: Mutex<Monitor>,
    log: Option<LogSink>,
    /// Told when engine state changes. Runs on engine threads: must not block
    /// or call back into the engine.
    changed: Option<crate::backend::ChangeSink>,
}

impl Telemetry {
    pub fn new(log: Option<LogSink>, changed: Option<crate::backend::ChangeSink>) -> Self {
        Telemetry {
            output_high_water: AtomicUsize::new(0),
            data: Default::default(),
            monitor: Mutex::new(Monitor::new(2000, 1000)),
            log,
            changed,
        }
    }
    pub fn data(&self) -> MutexGuard<'_, TelemetryData> {
        self.data.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn monitor(&self) -> MutexGuard<'_, Monitor> {
        self.monitor.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn log(&self, line: &str) {
        if let Some(log) = &self.log {
            log(line)
        }
    }
    pub fn bump(&self) {
        self.data().revision += 1;
        self.notify();
    }
    fn notify(&self) {
        if let Some(changed) = &self.changed {
            changed()
        }
    }
    /// Record an error, grouping repeats so the UI never floods.
    pub fn error(&self, error: MidiError) {
        let mut d = self.data();
        let same = d.errors.iter().position(|e| {
            e.error.code == error.code && e.error.endpoint_id == error.endpoint_id && e.error.route_id == error.route_id
        });
        let now = crate::core::now_ms();
        if let Some(i) = same {
            let mut entry = d.errors.remove(i).unwrap_or_else(|| unreachable!());
            entry.count += 1;
            entry.time_ms = now;
            entry.error.message = error.message;
            d.errors.push_back(entry);
        } else {
            let line = format!("{error}");
            d.errors.push_back(ErrorEntry { error, count: 1, time_ms: now });
            if d.errors.len() > MAX_ERRORS {
                d.errors.pop_front();
            }
            d.revision += 1;
            drop(d);
            self.log(&line);
            self.notify();
        }
    }
    pub fn row(&self, kind: RowKind, endpoint: &str, route: Option<&str>, message: Option<&crate::core::Message>, status: &str) {
        self.monitor().push(kind, endpoint, route, message, status);
    }
}
