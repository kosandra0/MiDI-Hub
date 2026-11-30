//! Thread-safe control API. Every change is validated, applied on the engine
//! thread, then persisted from the caller's thread.
use super::core::Core;
use super::*;
use crate::backend::{ChangeSink, EventSink, Inbound, MidiBackend};
use crate::config::{self, Config, PortDef, Preset, Profile, Settings};
use crate::core::{new_id, now_ms, Direction, EndpointRef, ErrorCode, Message, MessageClass, Result};
use crate::diagnostics::Logger;
use crate::engine::graph::{cycle_path, cyclic_routes};
use crate::engine::mapping::MappingStep;
use crate::engine::monitor::MonitorBatch;
use crate::engine::pipeline::{process, Stage};
use crate::engine::recorder::{Recording, MAX_FILE_BYTES};
use crate::engine::route::{Route, BUS_PREFIX, PC_SYNTH};
use crate::engine::smf::{self, SmfSummary, SmfType};
use crossbeam_channel::{bounded, never, select, unbounded, Sender};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const CALL_TIMEOUT: Duration = Duration::from_secs(20);
/// Quiet time required after a device change before reading the list. Reading
/// while Windows is still adding or removing devices can leave this process with
/// a permanently incomplete list (measured on Windows 10 22H2).
const DEVICE_DEBOUNCE: Duration = Duration::from_millis(2500);
const TEST_NOTE_MS: u64 = 400;

type Command = Box<dyn FnOnce(&mut Core) + Send>;

pub struct EngineOptions {
    /// `None` keeps everything in memory (tests).
    pub config_dir: Option<PathBuf>,
    pub backends: Vec<Box<dyn MidiBackend>>,
    /// Subscribe to Windows suspend/resume.
    pub power_events: bool,
    /// Lists device names as a newly started application would see them, to
    /// confirm a published port. A running process cannot rely on its own list.
    pub port_verifier: Option<PortVerifier>,
    /// Called (without blocking) when engine state changes.
    pub on_change: Option<ChangeSink>,
}

pub type PortVerifier = Box<dyn Fn() -> Result<Vec<String>> + Send + Sync>;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewInput {
    pub route: Route,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewMessage {
    pub bytes: Vec<u8>,
    pub summary: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub input: PreviewMessage,
    pub steps: Vec<MappingStep>,
    pub outputs: Vec<PreviewMessage>,
    pub blocked_at: Option<Stage>,
    pub blocked_rule: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreview {
    pub name: String,
    pub routes: Vec<String>,
    pub ports: Vec<String>,
    /// Endpoints referenced by the file that are not present now.
    pub unresolved: Vec<String>,
    pub warnings: Vec<String>,
}

pub struct Engine {
    commands: Sender<Command>,
    thread: Mutex<Option<JoinHandle<()>>>,
    /// Serialises change-then-save so files are written in order.
    changes: Mutex<()>,
    dir: Option<PathBuf>,
    telemetry: Arc<Telemetry>,
    dropped: Arc<AtomicU64>,
    port_verifier: Option<PortVerifier>,
    playback: Mutex<Option<(Arc<AtomicBool>, JoinHandle<()>)>>,
    #[cfg(windows)]
    _power: Option<crate::backend::windows::PowerWatch>,
}

fn invalid(message: impl Into<String>) -> MidiError {
    MidiError::new(ErrorCode::ConfigInvalid, message)
}

fn find_route<'a>(config: &'a mut Config, id: &str) -> Result<&'a mut Route> {
    config
        .active_mut()
        .routes
        .iter_mut()
        .find(|r| r.id == id)
        .ok_or_else(|| MidiError::new(ErrorCode::RouteInvalid, "that route no longer exists").route(id))
}

/// Reject a change that creates an unacknowledged loop; apply an
/// acknowledgement to every route of the loop it closes.
fn check_cycle(routes: &mut [Route], id: &str, before: &HashSet<String>) -> Result<()> {
    let cyclic = cyclic_routes(routes);
    if !cyclic.contains(id) {
        if let Some(r) = routes.iter_mut().find(|r| r.id == id) {
            r.allow_cycle = false;
        }
        return Ok(());
    }
    let Some(route) = routes.iter().find(|r| r.id == id).cloned() else { return Ok(()) };
    if !route.allow_cycle {
        let path = cycle_path(routes, &route).map(|p| p.join(" → ")).unwrap_or_default();
        return Err(MidiError::new(ErrorCode::RouteCycleWarning, format!("Loop: {path}")).route(id));
    }
    for r in routes.iter_mut().filter(|r| cyclic.contains(&r.id) && !before.contains(&r.id)) {
        r.allow_cycle = true;
    }
    Ok(())
}

impl Engine {
    pub fn start(options: EngineOptions) -> Result<Arc<Engine>> {
        let EngineOptions { config_dir, backends, power_events, port_verifier, on_change: state_changed } = options;
        let (mut config, load_warning) = match &config_dir {
            Some(dir) => {
                let loaded = config::load(dir);
                (loaded.config, loaded.warning)
            }
            None => (Config::default(), None),
        };
        // Temporary ports end with the session that made them.
        for p in &mut config.profiles {
            p.ports.retain(|port| port.persistent);
        }
        let logger = config_dir.as_ref().map(|d| Logger::new(d.join("logs")));
        let telemetry = Arc::new(Telemetry::new(logger.map(|l| Box::new(move |s: &str| l.line(s)) as LogSink), state_changed));
        let s = &config.settings;
        telemetry.monitor().configure(s.monitor_history as usize, s.monitor_rate_per_sec, s.monitor_enabled);
        if let Some(w) = &load_warning {
            telemetry.error(w.clone());
        }

        let (commands, command_rx) = unbounded::<Command>();
        let (midi_tx, midi_rx) = bounded::<Inbound>(INGRESS_CAPACITY);
        let (change_tx, change_rx) = bounded::<()>(1);
        let dropped = Arc::new(AtomicU64::new(0));
        let high_water = Arc::new(AtomicUsize::new(0));
        let sink: EventSink = {
            let (dropped, high_water) = (dropped.clone(), high_water.clone());
            Arc::new(move |event| {
                // Never block a device callback.
                if midi_tx.try_send(event).is_err() {
                    dropped.fetch_add(1, Ordering::Relaxed);
                }
                high_water.fetch_max(midi_tx.len(), Ordering::Relaxed);
            })
        };
        let on_change: ChangeSink = Arc::new(move || {
            let _ = change_tx.try_send(());
        });
        let paused = config.active().restore == config::Restore::StartPaused;
        let mut core = Core::new(backends, config, load_warning, telemetry.clone(), sink, high_water);
        core.paused = paused;

        let (ready_tx, ready_rx) = bounded::<()>(1);
        let thread = std::thread::Builder::new()
            .name("midi-engine".into())
            .spawn(move || {
                super::raise_thread_priority();
                for b in &mut core.backends {
                    b.watch(on_change.clone());
                }
                core.sync_ports();
                core.enumerate();
                core.reconcile();
                core.telemetry.log("engine ready");
                let _ = ready_tx.send(());
                let mut change_rx = change_rx;
                let mut midi_rx = midi_rx;
                while !core.stopped {
                    let timer = core.deadline().map(crossbeam_channel::at).unwrap_or_else(never);
                    select! {
                        recv(command_rx) -> c => match c { Ok(c) => c(&mut core), Err(_) => core.shutdown() },
                        recv(midi_rx) -> m => match m { Ok(m) => core.inbound(m), Err(_) => midi_rx = never() },
                        recv(change_rx) -> m => match m {
                            Ok(()) => core.device_changed(Instant::now() + DEVICE_DEBOUNCE),
                            Err(_) => change_rx = never(),
                        },
                        recv(timer) -> _ => {}
                    }
                    core.tick();
                }
            })
            .map_err(|e| MidiError::new(ErrorCode::BackendUnavailable, e.to_string()))?;
        ready_rx.recv_timeout(CALL_TIMEOUT).map_err(|_| MidiError::new(ErrorCode::IpcUnavailable, "the engine did not start"))?;

        #[cfg(windows)]
        let power = power_events
            .then(|| {
                let tx = commands.clone();
                crate::backend::windows::PowerWatch::new(Arc::new(move |event| {
                    let suspend = event == crate::backend::windows::PowerEvent::Suspend;
                    let _ = tx.send(Box::new(move |c: &mut Core| c.set_suspended(suspend)));
                }))
            })
            .flatten();
        #[cfg(not(windows))]
        let _ = power_events;

        Ok(Arc::new(Engine {
            commands,
            thread: Mutex::new(Some(thread)),
            changes: Mutex::new(()),
            dir: config_dir,
            telemetry,
            dropped,
            port_verifier,
            playback: Mutex::new(None),
            #[cfg(windows)]
            _power: power,
        }))
    }

    fn call<T: Send + 'static>(&self, f: impl FnOnce(&mut Core) -> T + Send + 'static) -> Result<T> {
        let gone = || MidiError::new(ErrorCode::IpcUnavailable, "the engine is not running");
        let (tx, rx) = bounded(1);
        self.commands
            .send(Box::new(move |c| {
                let _ = tx.send(f(c));
            }))
            .map_err(|_| gone())?;
        rx.recv_timeout(CALL_TIMEOUT).map_err(|_| gone())
    }

    fn persist(&self, config: &Config) -> Result<()> {
        let Some(dir) = &self.dir else { return Ok(()) };
        config::save(dir, config).map_err(|mut e| {
            e.message = format!("The change is active but was not saved. {}", e.message);
            self.telemetry.error(e.clone());
            e
        })
    }

    /// Apply a validated change to the configuration and persist it. Routes
    /// listed by `release` are silenced first.
    fn edit<T: Send + 'static>(
        &self,
        release: Option<String>,
        f: impl FnOnce(&mut Config) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let _order = self.changes.lock().unwrap_or_else(|e| e.into_inner());
        let (value, config) = self.call(move |core| {
            let mut next = core.config.clone();
            let value = f(&mut next)?;
            next.validate()?;
            if let Some(id) = release {
                core.release(|r, _| r == id);
                core.reset_breaker(&id);
            }
            core.config = next;
            core.enumerate();
            core.reconcile();
            Ok::<_, MidiError>((value, core.config.clone()))
        })??;
        self.persist(&config)?;
        Ok(value)
    }

    pub fn snapshot(&self) -> Result<Snapshot> {
        let mut s = self.call(|c| c.snapshot())?;
        s.counters.messages_queue_overflow_total += self.dropped.load(Ordering::Relaxed);
        self.add_timings(&mut s);
        Ok(s)
    }

    /// Copy the timing samples under the lock, then sort them here, on the
    /// caller's thread, with nothing locked.
    fn add_timings(&self, s: &mut Snapshot) {
        let (latency, routes, stages, outputs) = {
            let d = self.telemetry.data();
            (d.latency.clone(), d.route_latency.clone(), d.stages.clone(), d.outputs.clone())
        };
        s.latency = latency.summary();
        s.route_latency = routes.into_iter().map(|(k, v)| (k, v.summary())).collect();
        s.stages = StageTimings {
            ingress_wait: stages.ingress_wait.summary(),
            processing: stages.processing.summary(),
            guard: stages.guard.summary(),
            filter_and_mapping: stages.filter_and_mapping.summary(),
        };
        let mut all: HashMap<String, OutputStats> =
            std::mem::take(&mut s.outputs).into_iter().map(|o| (o.endpoint.clone(), o)).collect();
        for (id, o) in outputs {
            let entry = all.entry(id.clone()).or_insert_with(|| OutputStats { endpoint: id, ..Default::default() });
            entry.sends = o.sends;
            entry.slow_sends = o.slow_sends;
            entry.dropped = o.dropped;
            entry.failed = o.failed;
            entry.queue_high_water = o.queue_high_water;
            entry.wait = o.wait.summary();
            entry.send = o.send.summary();
        }
        s.outputs = all.into_values().collect();
        for o in &mut s.outputs {
            let name = s.endpoints.iter().find(|e| e.endpoint.id == o.endpoint).map(|e| e.endpoint.name.clone());
            o.name = name.unwrap_or_else(|| o.endpoint.clone());
            o.queue_capacity = OUTPUT_CAPACITY;
        }
        s.outputs.sort_by(|a, b| a.name.cmp(&b.name));
    }

    pub fn refresh(&self) -> Result<()> {
        self.call(|c| c.refresh())
    }

    /// Ask a newly started process about devices that routes are missing. Cheap
    /// to call after a device change; does nothing when nothing is missing.
    pub fn check_stale_devices(&self) -> Result<Vec<String>> {
        let Some(verify) = &self.port_verifier else { return Ok(vec![]) };
        // Mid-change, a newer process is simply ahead of us: say nothing yet.
        let missing = self.call(|c| if c.settling() { vec![] } else { c.missing_names() })?;
        let fresh: HashSet<String> =
            if missing.is_empty() { HashSet::new() } else { verify()?.into_iter().map(|n| n.to_lowercase()).collect() };
        let found: Vec<String> = missing.into_iter().filter(|n| fresh.contains(&n.to_lowercase())).collect();
        let hidden: HashSet<String> = found.iter().map(|n| n.to_lowercase()).collect();
        self.call(move |c| {
            if !c.settling() && c.hidden != hidden {
                c.hidden = hidden;
                c.telemetry.bump();
            }
        })?;
        Ok(found)
    }

    // ----------------------------------------------------------- routes ----

    pub fn save_route(&self, mut route: Route) -> Result<Route> {
        if route.id.is_empty() {
            route.id = new_id("route");
            route.created_ms = now_ms();
        }
        route.modified_ms = now_ms();
        route.validate().map_err(|m| MidiError::new(ErrorCode::RouteInvalid, m).route(&route.id))?;
        for (end, prefix) in [(&route.source, ":out:"), (&route.destination, ":in:")] {
            if end.id.contains(&format!("winmm{prefix}")) {
                return Err(MidiError::new(ErrorCode::RouteInvalid, "source and destination directions are reversed"));
            }
        }
        let id = route.id.clone();
        self.edit(Some(id.clone()), move |config| {
            let routes = &mut config.active_mut().routes;
            let before = cyclic_routes(routes);
            match routes.iter_mut().find(|r| r.id == route.id) {
                Some(existing) => {
                    route.created_ms = existing.created_ms;
                    *existing = route;
                }
                None => routes.push(route),
            }
            check_cycle(routes, &id, &before)?;
            Ok(routes.iter().find(|r| r.id == id).cloned().unwrap_or_else(|| unreachable!()))
        })
    }

    pub fn delete_route(&self, id: &str) -> Result<()> {
        let id = id.to_string();
        self.edit(Some(id.clone()), move |c| {
            find_route(c, &id)?;
            c.active_mut().routes.retain(|r| r.id != id);
            Ok(())
        })
    }

    pub fn set_route_enabled(&self, id: &str, enabled: bool, acknowledge_loop: bool) -> Result<()> {
        let id = id.to_string();
        self.edit(Some(id.clone()), move |c| {
            let before = cyclic_routes(&c.active().routes);
            let r = find_route(c, &id)?;
            r.enabled = enabled;
            r.modified_ms = now_ms();
            r.allow_cycle |= acknowledge_loop;
            if enabled {
                check_cycle(&mut c.active_mut().routes, &id, &before)?;
            }
            Ok(())
        })
    }

    pub fn set_route_muted(&self, id: &str, muted: bool) -> Result<()> {
        let id = id.to_string();
        // Reconcile releases the route's sounding notes when it stops.
        self.edit(None, move |c| {
            let r = find_route(c, &id)?;
            r.muted = muted;
            r.modified_ms = now_ms();
            Ok(())
        })
    }

    pub fn set_paused(&self, paused: bool) -> Result<()> {
        self.call(move |c| {
            c.paused = paused;
            if paused {
                c.panic(None);
            }
            c.reconcile();
        })
    }

    /// Mute (`false`) or unmute (`true`) every route of the active profile that
    /// plays through the PC's own synth. Returns how many routes that is.
    pub fn set_pc_sound(&self, on: bool) -> Result<usize> {
        self.edit(None, move |c| {
            let id = c.active_profile_id.clone();
            let mut mine: Vec<&mut Route> = c
                .profiles
                .iter_mut()
                .filter(|p| p.id == id)
                .flat_map(|p| p.routes.iter_mut())
                .filter(|r| r.destination.name == PC_SYNTH)
                .collect();
            // Asking for sound while every such route is disabled enables them;
            // otherwise the switch would turn on and nothing would play.
            let enable = on && mine.iter().all(|r| !r.enabled);
            for route in &mut mine {
                if route.muted == on || enable {
                    route.muted = !on;
                    route.enabled |= enable;
                    route.modified_ms = now_ms();
                }
            }
            Ok(mine.len())
        })
    }

    /// What the open inputs are playing. Does not wait for the engine thread.
    pub fn note_activity(&self) -> Vec<SourceNotes> {
        let now = Instant::now();
        let mut list: Vec<SourceNotes> = self.telemetry.data().keys.iter().map(|(id, k)| k.report(id, now)).collect();
        list.sort_by(|a, b| a.source.cmp(&b.source));
        list
    }

    pub fn panic(&self, route: Option<String>) -> Result<()> {
        self.stop_playback()?;
        self.call(move |c| c.panic(route.as_deref()))
    }

    pub fn reset_breaker(&self, id: &str) -> Result<()> {
        let id = id.to_string();
        self.call(move |c| c.reset_breaker(&id))
    }

    /// Open an input only so the monitor can show it.
    pub fn set_listening(&self, endpoint: &str, on: bool) -> Result<()> {
        let id = endpoint.to_string();
        self.call(move |c| {
            if !on {
                c.listening.remove(&id);
                c.reconcile();
                return Ok(());
            }
            if !c.endpoints.iter().any(|e| e.id == id && e.direction == Direction::Source) {
                return Err(MidiError::new(ErrorCode::EndpointNotFound, "that input is not present").endpoint(&id));
            }
            c.listening.insert(id.clone());
            c.reconcile();
            match c.snapshot().endpoints.into_iter().find(|e| e.endpoint.id == id).and_then(|e| e.error) {
                Some(e) => {
                    c.listening.remove(&id);
                    Err(e)
                }
                None => Ok(()),
            }
        })?
    }

    /// Send one message to an output because the user asked. A test Note On is
    /// followed by its Note Off.
    pub fn send_test(&self, endpoint: &str, bytes: &[u8]) -> Result<()> {
        let message = Message::new(bytes)
            .ok_or_else(|| MidiError::new(ErrorCode::MidiMessageInvalid, "those bytes are not one complete MIDI message"))?;
        if message.status() == 0xFF {
            return Err(MidiError::new(ErrorCode::MidiMessageInvalid, "System Reset is not available as a test message"));
        }
        let (id, m) = (endpoint.to_string(), message.clone());
        self.call(move |c| {
            if m.bytes().len() > c.config.settings.max_sysex_bytes as usize {
                return Err(MidiError::new(ErrorCode::SysexTooLarge, "the message is larger than the SysEx limit in Settings"));
            }
            c.send_direct(&id, m)
        })??;
        if message.class() == MessageClass::NoteOn {
            std::thread::sleep(Duration::from_millis(TEST_NOTE_MS));
            let id = endpoint.to_string();
            self.call(move |c| c.release_direct(&id))?;
        }
        Ok(())
    }

    /// Show what a route would do with a message. Nothing is sent.
    pub fn preview(&self, input: PreviewInput) -> Result<Preview> {
        let message = Message::new(&input.bytes)
            .ok_or_else(|| MidiError::new(ErrorCode::MidiMessageInvalid, "those bytes are not one complete MIDI message"))?;
        let mut probe = input.route;
        probe.id = "preview".into();
        probe.name = "preview".into();
        probe.source = EndpointRef { id: "preview-in".into(), name: String::new() };
        probe.destination = EndpointRef { id: "preview-out".into(), name: String::new() };
        probe.validate().map_err(|m| MidiError::new(ErrorCode::RouteInvalid, m))?;
        let mut steps = vec![];
        let p = process(&probe, &message, Some(&mut steps));
        let view = |m: &Message| PreviewMessage { bytes: m.bytes().to_vec(), summary: m.describe() };
        Ok(Preview {
            input: view(&message),
            steps,
            outputs: p.outputs.iter().map(view).collect(),
            blocked_at: p.blocked_at,
            blocked_rule: p.blocked_rule,
        })
    }

    // --------------------------------------------------------- settings ----

    pub fn save_settings(&self, mut settings: Settings) -> Result<()> {
        settings.validate().map_err(invalid)?;
        let monitor = (settings.monitor_history as usize, settings.monitor_rate_per_sec, settings.monitor_enabled);
        self.edit(None, move |c| {
            settings.extra = std::mem::take(&mut c.settings.extra);
            c.settings = settings;
            Ok(())
        })?;
        self.telemetry.monitor().configure(monitor.0, monitor.1, monitor.2);
        Ok(())
    }

    pub fn set_backend_selection(&self, selection: config::BackendChoice) -> Result<()> {
        use config::BackendChoice as B;
        let provider = self.call(|c| c.provider().is_some())?;
        let available = match selection {
            B::Automatic | B::Legacy => true,
            B::ThirdParty => provider,
            B::WindowsMidiServices => false,
        };
        if !available {
            return Err(MidiError::new(ErrorCode::BackendApiUnsupported, "that MIDI system is not available on this PC"));
        }
        self.edit(None, move |c| {
            c.backend_preferences.selection = selection;
            Ok(())
        })
    }

    pub fn save_preset(&self, mut preset: Preset) -> Result<()> {
        if preset.id.is_empty() {
            preset.id = new_id("preset");
        }
        self.edit(None, move |c| {
            match c.presets.iter_mut().find(|p| p.id == preset.id) {
                Some(p) => *p = preset,
                None => c.presets.push(preset),
            }
            Ok(())
        })
    }

    pub fn delete_preset(&self, id: &str) -> Result<()> {
        let id = id.to_string();
        self.edit(None, move |c| {
            c.presets.retain(|p| p.id != id);
            Ok(())
        })
    }

    // --------------------------------------------------------- profiles ----

    pub fn create_profile(&self, name: &str, copy_current: bool) -> Result<String> {
        let name = name.trim().to_string();
        self.edit(None, move |c| {
            let mut p = if copy_current { c.active().clone() } else { Profile::default() };
            p.id = new_id("profile");
            p.name = name;
            for r in &mut p.routes {
                r.id = new_id("route");
            }
            let id = p.id.clone();
            c.profiles.push(p);
            Ok(id)
        })
    }

    pub fn rename_profile(&self, id: &str, name: &str) -> Result<()> {
        let (id, name) = (id.to_string(), name.trim().to_string());
        self.edit(None, move |c| {
            let p = c.profiles.iter_mut().find(|p| p.id == id).ok_or_else(|| invalid("no such profile"))?;
            p.name = name;
            Ok(())
        })
    }

    pub fn set_profile_restore(&self, id: &str, restore: config::Restore) -> Result<()> {
        let id = id.to_string();
        self.edit(None, move |c| {
            let p = c.profiles.iter_mut().find(|p| p.id == id).ok_or_else(|| invalid("no such profile"))?;
            p.restore = restore;
            Ok(())
        })
    }

    pub fn delete_profile(&self, id: &str) -> Result<()> {
        let id = id.to_string();
        self.edit(None, move |c| {
            if c.active_profile_id == id {
                return Err(invalid("switch to another profile before deleting this one"));
            }
            if !c.profiles.iter().any(|p| p.id == id) {
                return Err(invalid("no such profile"));
            }
            c.profiles.retain(|p| p.id != id);
            Ok(())
        })
    }

    /// Route names that would not be able to run after switching.
    pub fn preview_switch(&self, id: &str) -> Result<Vec<String>> {
        let id = id.to_string();
        self.call(move |core| {
            // Answer from the devices present now, not the last notification.
            core.refresh();
            let p = core.config.profiles.iter().find(|p| p.id == id).ok_or_else(|| invalid("no such profile"))?;
            let ports: HashSet<&str> = p.ports.iter().map(|x| x.id.as_str()).collect();
            let present = |e: &EndpointRef, d: Direction| {
                e.id.starts_with(BUS_PREFIX)
                    || e.id.split(':').nth(1).is_some_and(|x| ports.contains(x))
                    || core.endpoints.iter().any(|p| p.id == e.id && p.direction == d && !p.ambiguous)
            };
            Ok(p.routes
                .iter()
                .filter(|r| r.enabled)
                .filter(|r| !present(&r.source, Direction::Source) || !present(&r.destination, Direction::Destination))
                .map(|r| r.name.clone())
                .collect())
        })?
    }

    pub fn switch_profile(&self, id: &str, apply_available: bool) -> Result<()> {
        let missing = self.preview_switch(id)?;
        if !missing.is_empty() && !apply_available {
            return Err(MidiError::new(
                ErrorCode::EndpointNotFound,
                format!("These routes have missing devices: {}", missing.join(", ")),
            ));
        }
        let id = id.to_string();
        let _order = self.changes.lock().unwrap_or_else(|e| e.into_inner());
        let config = self.call(move |core| {
            let mut next = core.config.clone();
            next.active_profile_id = id;
            next.validate()?;
            // Silence the old profile before its routes disappear.
            core.release(|_, _| true);
            core.config = next;
            core.sync_ports();
            core.paused = core.config.active().restore == config::Restore::StartPaused;
            core.enumerate();
            core.reconcile();
            Ok::<_, MidiError>(core.config.clone())
        })??;
        self.persist(&config)
    }

    pub fn export_profile(&self, id: &str, path: &Path) -> Result<()> {
        let id = id.to_string();
        let profile = self.call(move |c| c.config.profiles.iter().find(|p| p.id == id).cloned())?;
        let profile = profile.ok_or_else(|| invalid("no such profile"))?;
        config::write_atomic(path, config::export_profile(&profile)?.as_bytes())
    }

    fn read_import(path: &Path) -> Result<(Profile, Vec<String>)> {
        let text = config::read_limited(path, config::MAX_IMPORT_BYTES as u64).map_err(|mut e| {
            e.code = ErrorCode::ProfileImportRejected;
            e
        })?;
        config::parse_import(&text)
    }

    pub fn preview_import(&self, path: &Path) -> Result<ImportPreview> {
        let (profile, warnings) = Self::read_import(path)?;
        let present: HashSet<String> = self.call(|c| c.endpoints.iter().map(|e| e.id.clone()).collect())?;
        let mut unresolved: Vec<String> = profile
            .routes
            .iter()
            .flat_map(|r| [&r.source, &r.destination])
            .filter(|e| !e.id.starts_with(BUS_PREFIX) && !present.contains(&e.id))
            .map(|e| e.name.clone())
            .collect();
        unresolved.sort();
        unresolved.dedup();
        Ok(ImportPreview {
            name: profile.name,
            routes: profile.routes.iter().map(|r| format!("{}: {} → {}", r.name, r.source.name, r.destination.name)).collect(),
            ports: profile.ports.into_iter().map(|p| p.name).collect(),
            unresolved,
            warnings,
        })
    }

    /// Add the imported profile without activating it.
    pub fn apply_import(&self, path: &Path) -> Result<String> {
        let (profile, _) = Self::read_import(path)?;
        let id = profile.id.clone();
        self.edit(None, move |c| {
            c.profiles.push(profile);
            Ok(())
        })?;
        Ok(id)
    }

    // ------------------------------------------------------------ ports ----

    fn require_provider(&self) -> Result<()> {
        if self.call(|c| c.provider().is_some())? {
            Ok(())
        } else {
            Err(MidiError::new(ErrorCode::VirtualProviderNotInstalled, "this build cannot create virtual MIDI ports"))
        }
    }

    /// Publish ports and confirm Windows lists the new name to other programs.
    fn publish(&self, port_id: &str, name: &str) -> Result<()> {
        let (id, wanted) = (port_id.to_string(), name.to_string());
        self.call(move |c| {
            c.sync_ports();
            c.enumerate();
            let published = c.provider().is_some_and(|(_, p)| p.ports().iter().any(|x| x.0 == id));
            if published {
                return Ok(());
            }
            Err(c
                .telemetry
                .data()
                .errors
                .back()
                .map(|e| e.error.clone())
                .unwrap_or_else(|| MidiError::new(ErrorCode::EndpointCreateFailed, format!("\"{wanted}\" was not created"))))
        })??;
        let Some(verify) = &self.port_verifier else { return Ok(()) };
        for _ in 0..15 {
            if verify()?.iter().any(|n| n.eq_ignore_ascii_case(name)) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        Err(MidiError::new(
            ErrorCode::EndpointCreateFailed,
            format!("The provider accepted \"{name}\" but Windows does not list it."),
        ))
    }

    fn check_name_free(&self, name: &str, ignore_port: Option<String>) -> Result<()> {
        config::validate_port_name(name).map_err(|m| MidiError::new(ErrorCode::EndpointNameConflict, m))?;
        let wanted = name.to_string();
        let taken = self.call(move |c| {
            let own = ignore_port.and_then(|id| c.config.active().ports.iter().find(|p| p.id == id).map(|p| p.name.clone()));
            if own.as_ref().is_some_and(|o| o.eq_ignore_ascii_case(&wanted)) {
                return false;
            }
            c.system_names().iter().any(|n| n.eq_ignore_ascii_case(&wanted))
                || c.config.active().ports.iter().any(|p| p.name.eq_ignore_ascii_case(&wanted))
        })?;
        if taken {
            return Err(MidiError::new(ErrorCode::EndpointNameConflict, format!("\"{name}\" is already in use")));
        }
        Ok(())
    }

    pub fn create_port(&self, mut port: PortDef) -> Result<String> {
        self.require_provider()?;
        self.check_name_free(&port.name, None)?;
        port.id = new_id("port");
        let (id, name) = (port.id.clone(), port.name.clone());
        self.edit(None, move |c| {
            c.active_mut().ports.push(port);
            Ok(())
        })?;
        if let Err(e) = self.publish(&id, &name) {
            self.delete_port(&id, false)?;
            return Err(e);
        }
        self.refresh()?;
        Ok(id)
    }

    /// Providers cannot rename in place: the port is withdrawn and re-created,
    /// so other applications must reconnect.
    pub fn rename_port(&self, id: &str, name: &str) -> Result<()> {
        self.require_provider()?;
        self.check_name_free(name, Some(id.to_string()))?;
        let apply = |id: String, name: String| {
            self.edit(None, move |c| {
                let profile = c.active_mut();
                let port = profile.ports.iter_mut().find(|p| p.id == id).ok_or_else(|| invalid("no such port"))?;
                let old = std::mem::replace(&mut port.name, name.clone());
                for r in &mut profile.routes {
                    for end in [&mut r.source, &mut r.destination] {
                        if end.id.split(':').nth(1) == Some(id.as_str()) {
                            end.name = name.clone();
                        }
                    }
                }
                Ok(old)
            })
        };
        let old = apply(id.to_string(), name.to_string())?;
        if let Err(e) = self.publish(id, name) {
            apply(id.to_string(), old.clone())?;
            self.publish(id, &old)?;
            return Err(e);
        }
        self.refresh()
    }

    pub fn delete_port(&self, id: &str, delete_routes: bool) -> Result<()> {
        let id = id.to_string();
        let target = id.clone();
        self.edit(None, move |c| {
            let profile = c.active_mut();
            if !profile.ports.iter().any(|p| p.id == target) {
                return Err(invalid("no such port"));
            }
            profile.ports.retain(|p| p.id != target);
            if delete_routes {
                profile
                    .routes
                    .retain(|r| ![&r.source, &r.destination].iter().any(|e| e.id.split(':').nth(1) == Some(target.as_str())));
            }
            Ok(())
        })?;
        self.call(move |c| {
            c.release(|_, d| d.split(':').nth(1) == Some(id.as_str()));
            c.sync_ports();
            c.enumerate();
            c.reconcile();
        })
    }

    /// The specification's demonstration profile: one keyboard fanned out to
    /// four named ports. Only possible when ports can really be published.
    /// Returns the ports that could not be created.
    pub fn create_piano_workspace(&self, source: EndpointRef) -> Result<Vec<String>> {
        self.require_provider()?;
        if source.id.starts_with("virtual:") {
            return Err(invalid("choose a keyboard that is not a MIDI Hub port"));
        }
        let profile = self.create_profile("Piano Workspace", false)?;
        self.switch_profile(&profile, true)?;
        let mut failed = vec![];
        for target in ["Piano Logger", "Music Lab", "BTRP", "Browser Piano"] {
            let name = format!("MIDI Hub - {target}");
            let port = PortDef { name: name.clone(), group: "Piano".into(), persistent: true, ..Default::default() };
            match self.create_port(port) {
                Ok(id) => {
                    let prefix = self.call(|c| c.provider().map(|p| p.0.to_string()))?.unwrap_or_default();
                    let destination = EndpointRef { id: format!("{prefix}:{id}:out"), name: name.clone() };
                    self.save_route(Route { id: String::new(), ..Route::new(target, source.clone(), destination) })?;
                }
                Err(e) => failed.push(format!("{name}: {}", e.message)),
            }
        }
        Ok(failed)
    }

    pub fn set_port_muted(&self, id: &str, muted: bool) -> Result<()> {
        let id = id.to_string();
        self.edit(None, move |c| {
            let p = c.active_mut().ports.iter_mut().find(|p| p.id == id).ok_or_else(|| invalid("no such port"))?;
            p.muted = muted;
            Ok(())
        })
    }

    // ---------------------------------------------------------- monitor ----

    pub fn monitor_fetch(&self, after: u64, limit: usize) -> MonitorBatch {
        self.telemetry.monitor().since(after, limit.min(5000))
    }

    pub fn monitor_clear(&self) {
        self.telemetry.monitor().clear();
    }

    // --------------------------------------------------------- recorder ----

    pub fn record_start(&self, include_sysex: bool) -> Result<()> {
        self.stop_playback()?;
        self.call(move |c| c.recorder.start(include_sysex))
    }

    pub fn record_stop(&self) -> Result<()> {
        self.call(|c| c.recorder.stop())
    }

    pub fn recording_save(&self, path: &Path) -> Result<()> {
        let recording = self.call(|c| c.recorder.recording.clone())?;
        if recording.events.is_empty() {
            return Err(invalid("there is nothing recorded"));
        }
        let data = serde_json::to_vec(&recording).map_err(|e| invalid(e.to_string()))?;
        config::write_atomic(path, &data)
    }

    /// Write the recording as a Standard MIDI File. The recording is unchanged.
    pub fn export_midi(&self, path: &Path, kind: SmfType) -> Result<SmfSummary> {
        let (recording, names) = self.call(|c| {
            let names: HashMap<String, String> = c.endpoints.iter().map(|e| (e.id.clone(), e.name.clone())).collect();
            (c.recorder.recording.clone(), names)
        })?;
        // Built here, on the caller's thread: routing is not held up.
        let file = smf::export(&recording, kind, |id| names.get(id).cloned().unwrap_or_else(|| id.to_string()))?;
        config::write_atomic(path, &file.bytes)?;
        Ok(file.summary)
    }

    pub fn recording_load(&self, path: &Path) -> Result<usize> {
        let text = config::read_limited(path, MAX_FILE_BYTES)?;
        let recording: Recording = serde_json::from_str(&text)
            .map_err(|e| MidiError::new(ErrorCode::ProfileImportRejected, format!("not a recording: {e}")))?;
        recording.validate()?;
        let count = recording.events.len();
        self.stop_playback()?;
        self.call(move |c| {
            c.recorder.stop();
            c.recorder.recording = recording;
        })?;
        Ok(count)
    }

    pub fn play(self: &Arc<Self>, destination: &str, speed: f64, repeat: bool) -> Result<()> {
        if !(0.25..=4.0).contains(&speed) {
            return Err(invalid("speed must be between 0.25 and 4"));
        }
        self.stop_playback()?;
        let id = destination.to_string();
        let events = self.call(move |c| {
            c.recorder.stop();
            if !c.endpoints.iter().any(|e| e.id == id && e.direction == Direction::Destination) {
                return Err(MidiError::new(ErrorCode::EndpointNotFound, "choose a present output").endpoint(id));
            }
            if c.recorder.recording.events.is_empty() {
                return Err(invalid("there is nothing recorded"));
            }
            c.open_output_worker(&id)?;
            c.extra_outputs.insert(id);
            c.playing = true;
            Ok(c.recorder.recording.events.clone())
        })??;
        let cancel = Arc::new(AtomicBool::new(false));
        let (engine, stop, id) = (Arc::downgrade(self), cancel.clone(), destination.to_string());
        let thread = std::thread::Builder::new()
            .name("midi-playback".into())
            .spawn(move || {
                'outer: loop {
                    let start = Instant::now();
                    for event in &events {
                        let due = start + Duration::from_secs_f64(event.t_us as f64 / 1e6 / speed);
                        while Instant::now() < due {
                            if stop.load(Ordering::Acquire) {
                                break 'outer;
                            }
                            std::thread::sleep(due.saturating_duration_since(Instant::now()).min(Duration::from_millis(20)));
                        }
                        let Some(engine) = engine.upgrade() else { break 'outer };
                        let Some(message) = Message::new(&event.bytes) else { continue };
                        let id = id.clone();
                        if stop.load(Ordering::Acquire)
                            || !matches!(engine.call(move |c| c.send_direct(&id, message)), Ok(Ok(())))
                        {
                            break 'outer;
                        }
                    }
                    if !repeat || stop.load(Ordering::Acquire) {
                        break;
                    }
                    // A recording of near-zero length must not spin.
                    std::thread::sleep(Duration::from_millis(50));
                    if let Some(engine) = engine.upgrade() {
                        let id = id.clone();
                        let _ = engine.call(move |c| c.release_direct(&id));
                    }
                }
                if let Some(engine) = engine.upgrade() {
                    let id = id.clone();
                    let _ = engine.call(move |c| {
                        c.release_direct(&id);
                        c.playing = false;
                    });
                }
            })
            .map_err(|e| invalid(e.to_string()))?;
        *self.playback.lock().unwrap_or_else(|e| e.into_inner()) = Some((cancel, thread));
        Ok(())
    }

    pub fn stop_playback(&self) -> Result<()> {
        let current = self.playback.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some((cancel, thread)) = current {
            cancel.store(true, Ordering::Release);
            // The playback thread may itself hold the last engine reference.
            if thread.thread().id() != std::thread::current().id() {
                let _ = thread.join();
            }
        }
        Ok(())
    }

    // -------------------------------------------------------- lifecycle ----

    /// Used by power notifications and tests.
    pub fn set_suspended(&self, suspended: bool) -> Result<()> {
        self.call(move |c| c.set_suspended(suspended))
    }

    /// Stop routing and release every device and port. Idempotent.
    pub fn shutdown(&self) {
        let _ = self.stop_playback();
        let _ = self.call(|c| c.shutdown());
        let thread = self.thread.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(t) = thread {
            if t.thread().id() != std::thread::current().id() {
                let _ = t.join();
            }
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.shutdown();
    }
}
