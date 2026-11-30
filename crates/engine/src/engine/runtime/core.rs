//! State owned exclusively by the engine thread.
use super::output::{Outgoing, OutputWorker};
use super::*;
use crate::backend::{EventSink, Inbound, InputConnection, InputOptions, MidiBackend};
use crate::core::MessageClass;
use crate::core::{fnv1a, Capabilities, Direction, EndpointKind, ErrorCode, Message, MidiEvent, Result};
use crate::engine::graph::{cycle_path, cyclic_routes};
use crate::engine::guard::{Breaker, Limits, Trip};
use crate::engine::notes::{panic_messages, NoteTracker, Release};
use crate::engine::pipeline::process;
use crate::engine::recorder::Recorder;
use crate::engine::route::{Route, BUS_PREFIX};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const TIMING_SAMPLE: u64 = 16;
/// Stands for the pedal where a key is named by (channel, note).
const PEDAL_KEY: u8 = 255;

/// What each held key turned into: (route, channel, note) to the destination and
/// the Note Ons that were sent for it.
type PairedNotes = HashMap<(String, u8, u8), (String, Vec<Message>)>;

/// A mapping limited by velocity or message type can match a Note On and not its
/// Note Off. For routes with such a rule, the Note Off is rebuilt from what its
/// Note On became.
fn pair_notes(paired: &mut PairedNotes, route: &Route, input: &Message, outputs: &mut Vec<Message>) {
    // Only a rule limited by velocity or message type can treat the two apart.
    if !route.mappings.iter().any(|m| m.enabled && (m.conditions.velocity.is_some() || !m.conditions.classes.is_empty())) {
        return;
    }
    let (Some(channel), Some(note)) = (input.channel(), input.note()) else { return };
    let key = (route.id.clone(), channel, note);
    match input.class() {
        MessageClass::NoteOn => {
            let entry = paired.entry(key).or_insert_with(|| (route.destination.id.clone(), vec![]));
            for m in outputs.iter().filter(|m| m.class() == MessageClass::NoteOn) {
                if !entry.1.iter().any(|x| x.channel() == m.channel() && x.data1() == m.data1()) {
                    entry.1.push(m.clone());
                }
            }
        }
        MessageClass::NoteOff => {
            if let Some((_, ons)) = paired.remove(&key) {
                let velocity = if input.status() & 0xF0 == 0x80 { input.data2() } else { 0 };
                *outputs = ons.iter().map(|on| Message::note_off(on.status() & 0x0F, on.data1(), velocity)).collect();
            }
        }
        _ => {}
    }
}
const MAX_BUS_QUEUE: usize = 1024;
const FOLLOW_UP: Duration = Duration::from_secs(2);
/// Seconds between attempts. A USB device can take tens of seconds to open
/// again after the PC wakes, with no further change notice.
const RETRY_BACKOFF: [u64; 6] = [1, 2, 4, 8, 16, 30];
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Default)]
struct Activity {
    messages: u64,
    last_ms: u64,
}

pub(crate) struct Core {
    pub backends: Vec<Box<dyn MidiBackend>>,
    pub config: Config,
    pub load_warning: Option<MidiError>,
    pub endpoints: Vec<Endpoint>,
    pub telemetry: Arc<Telemetry>,
    pub sink: EventSink,
    pub ingress_high_water: Arc<AtomicUsize>,
    pub paused: bool,
    pub stopped: bool,
    pub suspended: bool,
    events_seen: u64,
    paired: PairedNotes,
    pub recorder: Recorder,
    pub playing: bool,
    pub listening: HashSet<String>,
    inputs: HashMap<String, Box<dyn InputConnection>>,
    outputs: HashMap<String, OutputWorker>,
    /// Outputs opened only for a user test or playback.
    pub extra_outputs: HashSet<String>,
    open_errors: HashMap<String, MidiError>,
    breakers: HashMap<String, (Breaker, String)>,
    notes: NoteTracker,
    activity: HashMap<String, Activity>,
    /// Endpoints that disappeared while in use.
    lost: HashSet<String>,
    /// Names of every port this process has published (lower case). Windows can
    /// keep listing them in this process after they are withdrawn.
    ours: HashSet<String>,
    /// Lower-case names last seen only by a newly started process.
    pub hidden: HashSet<String>,
    /// Second look after a device change: Windows can list late.
    follow_up: Option<Instant>,
    /// Routes on a cycle; rebuilt by `reconcile`.
    cyclic: HashSet<String>,
    /// Routes that currently forward messages; rebuilt by `reconcile`.
    live: HashSet<String>,
    retry: Option<(Instant, usize)>,
    pub refresh_at: Option<Instant>,
    started: Instant,
}

fn backend_of(id: &str) -> &str {
    id.split(':').next().unwrap_or("")
}

impl Core {
    pub fn new(
        backends: Vec<Box<dyn MidiBackend>>,
        config: Config,
        load_warning: Option<MidiError>,
        telemetry: Arc<Telemetry>,
        sink: EventSink,
        ingress_high_water: Arc<AtomicUsize>,
    ) -> Core {
        Core {
            backends,
            config,
            load_warning,
            endpoints: vec![],
            telemetry,
            sink,
            ingress_high_water,
            paused: false,
            stopped: false,
            suspended: false,
            events_seen: 0,
            paired: Default::default(),
            recorder: Recorder::default(),
            playing: false,
            listening: HashSet::new(),
            inputs: HashMap::new(),
            outputs: HashMap::new(),
            extra_outputs: HashSet::new(),
            open_errors: HashMap::new(),
            breakers: HashMap::new(),
            notes: NoteTracker::default(),
            activity: HashMap::new(),
            lost: HashSet::new(),
            ours: HashSet::new(),
            hidden: HashSet::new(),
            follow_up: None,
            live: HashSet::new(),
            cyclic: HashSet::new(),
            retry: None,
            refresh_at: None,
            started: Instant::now(),
        }
    }

    fn routes(&self) -> &[Route] {
        &self.config.active().routes
    }

    pub fn provider(&mut self) -> Option<(&'static str, &mut dyn crate::backend::VirtualEndpointProvider)> {
        for b in &mut self.backends {
            let id = b.id();
            if let Some(p) = b.virtual_provider() {
                return Some((id, p));
            }
        }
        None
    }

    fn published(&mut self) -> Vec<(String, String)> {
        self.provider().map(|(_, p)| p.ports()).unwrap_or_default()
    }

    /// Names of devices other software provides (our own ports excluded).
    pub fn system_names(&mut self) -> Vec<String> {
        let mut names = vec![];
        for b in &mut self.backends {
            if b.virtual_provider().is_none() {
                if let Ok(list) = b.enumerate() {
                    names.extend(list.into_iter().map(|e| e.name).filter(|n| !self.ours.contains(&n.to_lowercase())));
                }
            }
        }
        names
    }

    pub fn enumerate(&mut self) {
        let mut all: Vec<Endpoint> = vec![];
        let published = self.published();
        self.ours.extend(published.into_iter().map(|p| p.1.to_lowercase()));
        let ours = &self.ours;
        for b in &mut self.backends {
            let provider = b.virtual_provider().is_some();
            match b.enumerate() {
                Ok(list) => all.extend(
                    list.into_iter()
                        // The OS also lists our own ports; opening those would loop.
                        .filter(|e| provider || !ours.contains(&e.name.to_lowercase())),
                ),
                Err(e) => self.telemetry.error(e),
            }
        }
        let mut buses = HashSet::new();
        for r in self.config.active().routes.iter() {
            for e in [&r.source, &r.destination] {
                if e.id.starts_with(BUS_PREFIX) && buses.insert(e.id.clone()) {
                    for direction in [Direction::Source, Direction::Destination] {
                        all.push(Endpoint {
                            id: e.id.clone(),
                            name: e.name.clone(),
                            backend: "bus".into(),
                            direction,
                            kind: EndpointKind::Internal,
                            ambiguous: false,
                        });
                    }
                }
            }
        }
        self.endpoints = all;
    }

    /// Re-scan devices, dropping sessions whose device vanished.
    pub fn refresh(&mut self) {
        if self.stopped {
            return;
        }
        self.refresh_at = None;
        let before = self.endpoints.clone();
        self.enumerate();
        let present: HashSet<&str> = self.endpoints.iter().map(|e| e.id.as_str()).collect();
        let gone_in: Vec<String> = self.inputs.keys().filter(|k| !present.contains(k.as_str())).cloned().collect();
        let gone_out: Vec<String> = self.outputs.keys().filter(|k| !present.contains(k.as_str())).cloned().collect();
        let name_of = |id: &str| before.iter().find(|e| e.id == id).map(|e| e.name.clone()).unwrap_or_default();
        for id in &gone_in {
            self.inputs.remove(id);
        }
        for id in &gone_out {
            self.notes.forget_destination(id);
            if let Some(w) = self.outputs.remove(id) {
                w.cancel(None);
                w.shutdown(SHUTDOWN_TIMEOUT);
            }
        }
        for id in gone_in.iter().chain(&gone_out) {
            if self.lost.insert(id.clone()) {
                self.telemetry
                    .error(MidiError::new(ErrorCode::DeviceDisconnected, format!("{} was removed", name_of(id))).endpoint(id));
            }
        }
        // A device lost mid-note on its input side: release what it was playing.
        if !gone_in.is_empty() {
            let routes: HashSet<String> =
                self.routes().iter().filter(|r| gone_in.contains(&r.source.id)).map(|r| r.id.clone()).collect();
            self.release(|r, _| routes.contains(r));
        }
        self.open_errors.clear();
        self.reconcile();
        if before != self.endpoints {
            self.telemetry.bump();
        }
    }

    fn present(&self, id: &str, direction: Direction) -> Option<&Endpoint> {
        self.endpoints.iter().find(|e| e.id == id && e.direction == direction)
    }

    fn muted_port(&self, endpoint: &str) -> bool {
        self.config.active().ports.iter().any(|p| p.muted && endpoint.split(':').nth(1) == Some(p.id.as_str()))
    }

    fn resolve_problem(&self, route: &Route) -> Option<String> {
        for (end, direction, label) in
            [(&route.source, Direction::Source, "Source"), (&route.destination, Direction::Destination, "Destination")]
        {
            match self.present(&end.id, direction) {
                None => return Some(format!("{label} \"{}\" is not present.", end.name)),
                Some(e) if e.ambiguous => {
                    return Some(format!("{label} \"{}\" cannot be told apart from an identical device.", end.name))
                }
                _ => {}
            }
        }
        None
    }

    /// Whether a route should hold device sessions.
    fn runnable(&self, route: &Route, cyclic: &HashSet<String>) -> bool {
        route.enabled
            && !self.paused
            && !self.suspended
            && !(cyclic.contains(&route.id) && !route.allow_cycle)
            && self.resolve_problem(route).is_none()
    }

    /// Open and close device sessions to match the configuration. Outputs open
    /// before inputs so nothing is sent before its destination is ready.
    pub fn reconcile(&mut self) {
        if self.stopped {
            return;
        }
        let cyclic = cyclic_routes(self.routes());
        let mut want_in: HashSet<String> = self.listening.clone();
        let mut want_out: HashSet<String> = self.extra_outputs.clone();
        let runnable: Vec<(String, String)> = self
            .routes()
            .iter()
            .filter(|r| self.runnable(r, &cyclic))
            .map(|r| (r.source.id.clone(), r.destination.id.clone()))
            .collect();
        for (source, destination) in &runnable {
            want_in.insert(source.clone());
            want_out.insert(destination.clone());
        }
        if self.suspended {
            want_in.clear();
            want_out.clear();
        }
        want_in.retain(|id| !id.starts_with(BUS_PREFIX) && self.present(id, Direction::Source).is_some());
        want_out.retain(|id| !id.starts_with(BUS_PREFIX) && self.present(id, Direction::Destination).is_some());

        // Release notes of routes that no longer run, while outputs are open.
        let was_live = std::mem::take(&mut self.live);
        self.live = self
            .routes()
            .iter()
            .filter(|r| self.runnable(r, &cyclic) && !r.muted)
            .filter(|r| !self.muted_port(&r.source.id) && !self.muted_port(&r.destination.id))
            .map(|r| r.id.clone())
            .collect();
        self.cyclic = cyclic.clone();
        let live = self.live.clone();
        // A stopped route's delayed messages are dropped, held note or not.
        for stopped in was_live.difference(&live) {
            for worker in self.outputs.values() {
                worker.cancel_delayed(stopped);
            }
        }
        self.release(|r, _| !r.is_empty() && !live.contains(r));

        self.inputs.retain(|id, _| want_in.contains(id));
        let closing: Vec<String> = self.outputs.keys().filter(|k| !want_out.contains(*k)).cloned().collect();
        for id in closing {
            if let Some(w) = self.outputs.remove(&id) {
                if !w.shutdown(SHUTDOWN_TIMEOUT) {
                    self.telemetry
                        .error(MidiError::new(ErrorCode::EngineShutdownTimeout, "an output did not close in time").endpoint(id));
                }
            }
        }

        let max_sysex = self.config.settings.max_sysex_bytes as usize;
        let mut failed = false;
        let new_out: Vec<String> = want_out.into_iter().filter(|i| !self.outputs.contains_key(i)).collect();
        for id in new_out {
            let result = self.open_output_worker(&id);
            failed |= !self.note_open(&id, result.err());
        }
        let new_in: Vec<String> = want_in.into_iter().filter(|i| !self.inputs.contains_key(i)).collect();
        for id in new_in {
            let sink = self.sink.clone();
            let result = match self.backends.iter_mut().find(|b| b.id() == backend_of(&id)) {
                Some(b) => b.open_input(&id, InputOptions { max_sysex }, sink),
                None => Err(MidiError::new(ErrorCode::EndpointNotFound, "no backend for this input").endpoint(&id)),
            };
            let error = match result {
                Ok(c) => {
                    self.inputs.insert(id.clone(), c);
                    None
                }
                Err(e) => Some(e),
            };
            failed |= !self.note_open(&id, error);
        }
        if !failed {
            self.retry = None;
        }
        // A closed input is no longer playing anything.
        self.telemetry.data().keys.retain(|id, _| self.inputs.contains_key(id));
        self.telemetry.bump();
    }

    /// Returns true on success. Failures of reconnecting devices are retried a
    /// bounded number of times with backoff.
    fn note_open(&mut self, id: &str, error: Option<MidiError>) -> bool {
        let reconnecting = self.lost.contains(id);
        if reconnecting {
            self.telemetry.data().counters.route_reconnect_attempts_total += 1;
        }
        match error {
            None => {
                self.open_errors.remove(id);
                self.lost.remove(id);
                true
            }
            Some(e) => {
                if reconnecting {
                    self.telemetry.data().counters.route_reconnect_failures_total += 1;
                    let attempt = self.retry.map_or(0, |r| r.1);
                    if self.retry.is_none_or(|r| r.0 <= Instant::now()) && attempt < RETRY_BACKOFF.len() {
                        self.retry = Some((Instant::now() + Duration::from_secs(RETRY_BACKOFF[attempt]), attempt + 1));
                    }
                }
                self.open_errors.insert(id.to_string(), e.clone());
                self.telemetry.error(e);
                false
            }
        }
    }

    pub fn open_output_worker(&mut self, id: &str) -> Result<()> {
        if self.outputs.contains_key(id) {
            return Ok(());
        }
        let connection = self
            .backends
            .iter_mut()
            .find(|b| b.id() == backend_of(id))
            .ok_or_else(|| MidiError::new(ErrorCode::EndpointNotFound, "no backend for this output").endpoint(id))?
            .open_output(id)?;
        let worker = OutputWorker::spawn(id.to_string(), connection, self.telemetry.clone())
            .map_err(|e| MidiError::new(ErrorCode::OutputOpenFailed, e.to_string()).endpoint(id))?;
        self.outputs.insert(id.to_string(), worker);
        Ok(())
    }

    /// Postpone reading the device list until changes stop arriving.
    pub fn device_changed(&mut self, read_at: Instant) {
        self.refresh_at = Some(read_at);
        self.follow_up = None;
    }

    /// True while a device change is still being worked through.
    pub fn settling(&self) -> bool {
        self.refresh_at.is_some() || self.follow_up.is_some()
    }

    /// Next moment the engine thread must wake without new input.
    pub fn deadline(&self) -> Option<Instant> {
        [self.refresh_at, self.follow_up, self.retry.map(|r| r.0)].into_iter().flatten().min()
    }

    pub fn tick(&mut self) {
        let now = Instant::now();
        if self.refresh_at.is_some_and(|t| t <= now) {
            self.refresh();
            self.follow_up = Some(now + FOLLOW_UP);
        }
        if self.follow_up.is_some_and(|t| t <= now) {
            self.follow_up = None;
            let before = self.endpoints.clone();
            self.enumerate();
            let changed = before != self.endpoints;
            self.endpoints = before;
            if changed {
                self.refresh();
            } else {
                // Settled: let listeners look again.
                self.telemetry.bump();
            }
        }
        if let Some((at, attempt)) = self.retry {
            if at <= now {
                self.retry = Some((at, attempt));
                self.open_errors.clear();
                self.reconcile();
                // Nothing rescheduled: stop retrying.
                if self.retry.is_some_and(|r| r.0 <= now) {
                    self.retry = None;
                }
            }
        }
    }

    pub fn inbound(&mut self, inbound: Inbound) {
        if self.stopped {
            return;
        }
        match inbound {
            Inbound::Error { source, code } => {
                self.telemetry.data().counters.messages_invalid_total += 1;
                self.telemetry.row(RowKind::Error, &source, None, None, "invalid input");
                self.telemetry.error(MidiError::new(code, "input data was rejected").endpoint(source));
            }
            Inbound::Message(event) => self.event(event),
        }
    }

    fn event(&mut self, event: MidiEvent) {
        let picked_up = Instant::now();
        let waited = picked_up.saturating_duration_since(event.received);
        let sysex_len = (event.message.status() == 0xF0).then(|| event.message.bytes().len());
        {
            let mut d = self.telemetry.data();
            d.counters.messages_received_total += 1;
            d.stages.ingress_wait.push(waited.as_micros() as u64);
            d.counters.sysex_bytes_received_total += sysex_len.unwrap_or(0) as u64;
        }
        if sysex_len.is_some_and(|l| l > self.config.settings.max_sysex_bytes as usize) {
            self.telemetry.data().counters.messages_invalid_total += 1;
            self.telemetry.row(RowKind::Error, &event.source, None, Some(&event.message), "SysEx too large");
            self.telemetry.error(MidiError::new(ErrorCode::SysexTooLarge, "SysEx exceeded the limit").endpoint(&event.source));
            return;
        }
        if self.muted_port(&event.source) {
            return;
        }
        {
            let mut d = self.telemetry.data();
            d.counters.messages_parsed_total += 1;
            if !d.keys.contains_key(&event.source) {
                d.keys.insert(event.source.clone(), Default::default());
            }
            if let Some(keys) = d.keys.get_mut(&event.source) {
                keys.observe(&event.message, event.received);
            }
        }
        let activity = self.activity.entry(event.source.clone()).or_default();
        activity.messages += 1;
        activity.last_ms = crate::core::now_ms();
        self.telemetry.row(RowKind::Ingress, &event.source, None, Some(&event.message), "received");
        self.recorder.capture(&event.source, &event.message, event.received);
        if self.paused || self.suspended {
            return;
        }
        self.events_seen = self.events_seen.wrapping_add(1);
        let mut queue = std::collections::VecDeque::from([event]);
        while let Some(event) = queue.pop_front() {
            self.dispatch(&event, &mut queue);
        }
        self.telemetry.data().stages.processing.push(picked_up.elapsed().as_micros() as u64);
    }

    fn dispatch(&mut self, event: &MidiEvent, queue: &mut std::collections::VecDeque<MidiEvent>) {
        let limit = self.config.settings.rate_limit_per_sec;
        let hop_limit = self.config.settings.hop_limit;
        let profile = self.config.profiles.iter().position(|p| p.id == self.config.active_profile_id).unwrap_or(0);
        for i in 0..self.config.profiles[profile].routes.len() {
            let route = &self.config.profiles[profile].routes[i];
            if route.source.id != event.source || !self.live.contains(&route.id) {
                continue;
            }
            let to_bus = route.destination.id.starts_with(BUS_PREFIX);
            let breaker = self.breakers.entry(route.id.clone()).or_default();
            if breaker.0.tripped() {
                continue;
            }
            let limits = Limits::new(limit, self.cyclic.contains(&route.id));
            // Stage timings are sampled: the clock is read for one message in 16.
            let sample = (self.events_seen % TIMING_SAMPLE == 1).then(Instant::now);
            let trip = breaker.0.record(event.received, fnv1a(event.message.bytes()), limits);
            if let Some(start) = sample {
                self.telemetry.data().stages.guard.push(start.elapsed().as_micros() as u64);
            }
            if let Some(why) = trip {
                let id = route.id.clone();
                let reason = match why {
                    Trip::Flood => format!("more than {} messages in one second", limits.total),
                    Trip::Repeats => format!("one message repeated more than {} times in a second", limits.identical),
                };
                self.trip(&id, reason);
                continue;
            }
            let route = &self.config.profiles[profile].routes[i];
            let sample = (self.events_seen % TIMING_SAMPLE == 1).then(Instant::now);
            let mut processed = process(route, &event.message, None);
            if let Some(start) = sample {
                self.telemetry.data().stages.filter_and_mapping.push(start.elapsed().as_micros() as u64);
            }
            pair_notes(&mut self.paired, route, &event.message, &mut processed.outputs);
            if processed.outputs.is_empty() {
                let stage = processed.blocked_at.map(|s| s.label()).unwrap_or("filter");
                let status = match &processed.blocked_rule {
                    Some(rule) => format!("blocked by {stage}: {rule}"),
                    None => format!("blocked by {stage}"),
                };
                {
                    let mut d = self.telemetry.data();
                    d.counters.messages_filtered_total += 1;
                    d.route(&route.id).filtered += 1;
                }
                self.telemetry.row(RowKind::Filtered, &event.source, Some(&route.id), Some(&event.message), &status);
                continue;
            }
            if processed.mapped {
                self.telemetry.data().counters.messages_mapped_total += 1;
            }
            let (route_id, destination) = (route.id.clone(), route.destination.id.clone());
            let delay = Duration::from_millis(route.delay_ms as u64);
            if to_bus {
                if event.hops >= hop_limit {
                    self.trip(&route_id, format!("hop limit {hop_limit} reached (internal loop)"));
                    continue;
                }
                for message in processed.outputs {
                    if queue.len() >= MAX_BUS_QUEUE {
                        self.overflow(&route_id, &destination);
                        break;
                    }
                    let mut next = MidiEvent::new(destination.clone(), message);
                    next.received = event.received;
                    next.hops = event.hops + 1;
                    queue.push_back(next);
                }
                continue;
            }
            // The incoming key that owns whatever this message starts or ends.
            let key = (event.message.channel().unwrap_or(0), event.message.note().unwrap_or(PEDAL_KEY));
            for message in processed.outputs {
                let Some(worker) = self.outputs.get(&destination) else { break };
                let item = Outgoing {
                    route: route_id.clone(),
                    message: message.clone(),
                    received: Some(event.received),
                    due: event.received + delay,
                    queued_at: event.received,
                };
                let sent = match self.notes.release_key(&route_id, &destination, key, &message) {
                    Release::Untracked => worker.try_send(item),
                    Release::StillHeld => {
                        self.telemetry.row(
                            RowKind::Filtered,
                            &destination,
                            Some(&route_id),
                            Some(&message),
                            "held by another key",
                        );
                        continue;
                    }
                    // The release of an accepted note is never refused, and keeps
                    // its place (and delay) behind the note.
                    Release::Send(times) => (0..times).all(|_| worker.send_release(item.clone())),
                };
                let depth = worker.depth();
                self.telemetry.output_high_water.fetch_max(depth, Ordering::Relaxed);
                if sent {
                    self.notes.sent(&route_id, &destination, key, &message);
                } else {
                    self.overflow(&route_id, &destination);
                }
            }
        }
    }

    fn overflow(&mut self, route: &str, destination: &str) {
        {
            let mut d = self.telemetry.data();
            d.counters.messages_queue_overflow_total += 1;
            d.route(route).overflow += 1;
            d.output(destination).dropped += 1;
        }
        self.telemetry.error(
            MidiError::new(ErrorCode::QueueOverflow, "an output queue was full; newest messages dropped")
                .route(route)
                .endpoint(destination),
        );
    }

    fn trip(&mut self, route: &str, reason: String) {
        let entry = self.breakers.entry(route.to_string()).or_default();
        entry.0.trip();
        entry.1 = reason.clone();
        self.telemetry.data().counters.feedback_breaker_trips_total += 1;
        for worker in self.outputs.values() {
            worker.cancel(Some(route));
        }
        self.release(|r, _| r == route);
        self.telemetry.error(MidiError::new(ErrorCode::FeedbackCircuitBreaker, format!("route muted: {reason}")).route(route));
        self.telemetry.bump();
    }

    pub fn reset_breaker(&mut self, route: &str) {
        self.breakers.remove(route);
        self.reconcile();
    }

    /// Send Note Offs / pedal releases for the selected tracked state.
    pub fn release(&mut self, select: impl Fn(&str, &str) -> bool) {
        let released = self.notes.release(&select);
        // A stopped route has nothing left to pair a later Note Off with.
        self.paired.retain(|(route, _, _), (destination, _)| !select(route, destination));
        for (route, destination) in &released.affected {
            if let Some(worker) = self.outputs.get(destination) {
                worker.cancel_delayed(route);
            }
        }
        for (route, destination, message) in released.messages {
            if let Some(worker) = self.outputs.get(&destination) {
                worker.send_cleanup(&route, message);
            }
        }
    }

    /// Stop sound on the selected destinations. `route = None` means all.
    pub fn panic(&mut self, route: Option<&str>) {
        let destinations: Vec<String> = match route {
            Some(id) => self.routes().iter().filter(|r| r.id == id).map(|r| r.destination.id.clone()).collect(),
            None => self
                .endpoints
                .iter()
                .filter(|e| e.direction == Direction::Destination && e.kind != EndpointKind::Internal)
                .map(|e| e.id.clone())
                .filter(|id| self.outputs.contains_key(id))
                .collect(),
        };
        for worker in self.outputs.values() {
            worker.cancel(route);
        }
        self.release(|r, _| route.is_none_or(|id| id == r));
        if route.is_none() {
            self.telemetry.data().keys.values_mut().for_each(|k| k.release_all());
        }
        for destination in destinations {
            if let Some(worker) = self.outputs.get(&destination) {
                for m in panic_messages() {
                    worker.send_cleanup("", m);
                }
            }
        }
        self.telemetry.log("panic sent");
    }

    /// A user-initiated send (test or playback) to one destination.
    pub fn send_direct(&mut self, destination: &str, message: Message) -> Result<()> {
        if self.present(destination, Direction::Destination).is_none() {
            return Err(MidiError::new(ErrorCode::EndpointNotFound, "that output is not present").endpoint(destination));
        }
        if !self.outputs.contains_key(destination) {
            self.open_output_worker(destination)?;
            self.extra_outputs.insert(destination.to_string());
        }
        let now = Instant::now();
        let key = (message.channel().unwrap_or(0), message.note().unwrap_or(PEDAL_KEY));
        let release = self.notes.release_key("", destination, key, &message);
        let item = Outgoing { route: String::new(), message: message.clone(), received: None, due: now, queued_at: now };
        let sent = match release {
            Release::Untracked => self.outputs.get(destination).is_some_and(|w| w.try_send(item)),
            Release::StillHeld => true,
            Release::Send(times) => {
                self.outputs.get(destination).is_some_and(|w| (0..times).all(|_| w.send_release(item.clone())))
            }
        };
        if sent {
            self.notes.sent("", destination, key, &message);
        }
        if sent {
            Ok(())
        } else {
            Err(MidiError::new(ErrorCode::QueueOverflow, "the output queue is full").endpoint(destination))
        }
    }

    pub fn release_direct(&mut self, destination: &str) {
        self.release(|r, d| r.is_empty() && d == destination);
    }

    pub fn set_suspended(&mut self, suspended: bool) {
        if suspended {
            self.release(|_, _| true);
        }
        self.suspended = suspended;
        self.telemetry.log(if suspended { "system suspending" } else { "system resumed" });
        if suspended {
            // What was open now has to come back: treat it like a lost device,
            // so a failed reopen is retried.
            let open: Vec<String> = self.inputs.keys().chain(self.outputs.keys()).cloned().collect();
            self.lost.extend(open);
            self.retry = None;
            self.reconcile();
        } else {
            // Handles from before sleep may be stale: reopen everything.
            self.inputs.clear();
            for (_, w) in self.outputs.drain() {
                w.shutdown(SHUTDOWN_TIMEOUT);
            }
            self.refresh_at = Some(Instant::now() + Duration::from_secs(1));
        }
    }

    pub fn shutdown(&mut self) {
        if self.stopped {
            return;
        }
        self.telemetry.log("engine stopping");
        self.inputs.clear();
        self.release(|_, _| true);
        for (id, w) in self.outputs.drain() {
            if !w.shutdown(SHUTDOWN_TIMEOUT) {
                self.telemetry
                    .error(MidiError::new(ErrorCode::EngineShutdownTimeout, "an output did not close in time").endpoint(id));
            }
        }
        let ports = self.published();
        let mut errors = vec![];
        if let Some((_, p)) = self.provider() {
            errors.extend(ports.into_iter().filter_map(|(id, _)| p.remove_port(&id).err()));
        }
        errors.into_iter().for_each(|e| self.telemetry.error(e));
        self.stopped = true;
        self.refresh_at = None;
        self.follow_up = None;
        self.retry = None;
        self.telemetry.bump();
    }

    /// Publish the active profile's ports and withdraw any others.
    pub fn sync_ports(&mut self) {
        let wanted: Vec<(String, String)> = self.config.active().ports.iter().map(|p| (p.id.clone(), p.name.clone())).collect();
        let mut errors = vec![];
        let mut doomed = vec![];
        if let Some((backend, p)) = self.provider() {
            for (id, name) in p.ports() {
                if !wanted.contains(&(id.clone(), name)) {
                    doomed.push(format!("{backend}:{id}:"));
                    errors.extend(p.remove_port(&id).err());
                }
            }
        }
        // Sessions on withdrawn ports must close.
        for prefix in doomed {
            self.inputs.retain(|k, _| !k.starts_with(&prefix));
            self.outputs.retain(|k, _| !k.starts_with(&prefix));
        }
        if let Some((_, p)) = self.provider() {
            let have = p.ports();
            for (id, name) in wanted {
                if !have.iter().any(|h| h.0 == id) {
                    errors.extend(p.create_port(&id, &name).err());
                }
            }
        }
        errors.into_iter().for_each(|e| self.telemetry.error(e));
    }

    fn route_status(&self, route: &Route, cyclic: &HashSet<String>) -> RouteStatus {
        let tripped = self.breakers.get(&route.id).filter(|b| b.0.tripped());
        let failing = self.telemetry.data().failing.contains(&route.id);
        let open_problem = [&route.source.id, &route.destination.id].iter().find_map(|id| self.open_errors.get(*id));
        let (state, detail) = if !route.enabled {
            (RouteState::Disabled, String::new())
        } else if let Some(b) = tripped {
            (RouteState::Tripped, format!("Muted by the safety breaker: {}.", b.1))
        } else if cyclic.contains(&route.id) && !route.allow_cycle {
            let path = cycle_path(self.routes(), route).map(|p| p.join(" → ")).unwrap_or_default();
            (RouteState::Blocked, format!("Loop not acknowledged: {path}"))
        } else if let Some(problem) = self.resolve_problem(route) {
            (RouteState::Unresolved, problem)
        } else if self.paused || self.suspended {
            (RouteState::Paused, "Routing is paused.".into())
        } else if route.muted {
            (RouteState::Muted, String::new())
        } else if self.muted_port(&route.source.id) || self.muted_port(&route.destination.id) {
            (RouteState::Muted, "A port on this route is muted.".into())
        } else if let Some(e) = open_problem {
            (RouteState::Unavailable, e.message.clone())
        } else if failing {
            (RouteState::Degraded, "The last send to the destination failed.".into())
        } else {
            (RouteState::Active, String::new())
        };
        let candidates = |end: &crate::core::EndpointRef, direction| {
            if self.present(&end.id, direction).is_some_and(|e| !e.ambiguous) {
                vec![]
            } else {
                self.endpoints
                    .iter()
                    .filter(|e| e.direction == direction && e.name.eq_ignore_ascii_case(&end.name))
                    .cloned()
                    .collect()
            }
        };
        RouteStatus {
            id: route.id.clone(),
            state,
            detail,
            cyclic: cyclic.contains(&route.id),
            counters: self.telemetry.data().routes.get(&route.id).cloned().unwrap_or_default(),
            source_candidates: candidates(&route.source, Direction::Source),
            destination_candidates: candidates(&route.destination, Direction::Destination),
        }
    }

    /// Names of endpoints that enabled routes want but this process lacks.
    pub fn missing_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .routes()
            .iter()
            .filter(|r| r.enabled)
            .flat_map(|r| [(&r.source, Direction::Source), (&r.destination, Direction::Destination)])
            .filter(|(e, d)| !e.id.starts_with(BUS_PREFIX) && self.present(&e.id, *d).is_none())
            // A present device with that name is offered as a replacement instead.
            .filter(|(e, d)| !self.endpoints.iter().any(|p| p.direction == *d && p.name.eq_ignore_ascii_case(&e.name)))
            .map(|(e, _)| e.name.clone())
            .collect();
        names.sort();
        names.dedup();
        names
    }

    pub fn statuses(&self) -> Vec<RouteStatus> {
        let cyclic = cyclic_routes(self.routes());
        self.routes().iter().map(|r| self.route_status(r, &cyclic)).collect()
    }

    pub fn snapshot(&mut self) -> Snapshot {
        let routes = self.statuses();
        let stale_devices = self.missing_names().into_iter().filter(|n| self.hidden.contains(&n.to_lowercase())).collect();
        let published: Vec<String> = self.published().into_iter().map(|p| p.0).collect();
        let virtual_provider = self.provider().is_some();
        let mut backends: Vec<BackendStatus> = self.backends.iter().map(|b| b.status()).collect();
        #[cfg(windows)]
        backends.push(crate::backend::windows::windows_midi_services_status(crate::backend::windows::os_info().build));
        if !virtual_provider {
            backends.push(BackendStatus {
                id: "virtual".into(),
                name: "Virtual port provider".into(),
                state: "notIncluded".into(),
                detail: "This build includes no virtual MIDI driver provider, so it cannot create ports. Ports created by a separately installed loopback tool appear as ordinary devices.".into(),
                version: None,
                capabilities: None::<Capabilities>,
            });
        }
        let endpoints = self
            .endpoints
            .iter()
            .map(|e| {
                let activity = self.activity.get(&e.id);
                let source = e.direction == Direction::Source;
                EndpointStatus {
                    endpoint: e.clone(),
                    open: if source { self.inputs.contains_key(&e.id) } else { self.outputs.contains_key(&e.id) },
                    muted: self.muted_port(&e.id),
                    listening: source && self.listening.contains(&e.id),
                    messages: if source { activity.map_or(0, |a| a.messages) } else { 0 },
                    last_activity_ms: if source { activity.map(|a| a.last_ms) } else { None },
                    error: self.open_errors.get(&e.id).cloned(),
                }
            })
            .collect();
        let state = if self.stopped {
            EngineState::Stopped
        } else if routes.iter().any(|r| {
            matches!(
                r.state,
                RouteState::Unresolved
                    | RouteState::Unavailable
                    | RouteState::Blocked
                    | RouteState::Tripped
                    | RouteState::Degraded
            )
        }) {
            EngineState::Degraded
        } else {
            EngineState::Ready
        };
        let recorder = RecorderStatus {
            recording: self.recorder.active(),
            playing: self.playing,
            events: self.recorder.recording.events.len(),
            duration_ms: self.recorder.recording.events.last().map_or(0, |e| e.t_us / 1000),
            full: self.recorder.full,
        };
        let sampled = self.telemetry.monitor().sampled_total;
        let d = self.telemetry.data();
        let mut counters = d.counters.clone();
        counters.monitor_rows_sampled_total = sampled;
        Snapshot {
            revision: d.revision,
            state,
            paused: self.paused,
            uptime_ms: self.started.elapsed().as_millis() as u64,
            endpoints,
            routes,
            backends,
            counters,
            // Percentiles are worked out by the caller: sorting here would hold
            // up routing every time the window asks for status.
            latency: Default::default(),
            route_latency: Default::default(),
            stages: Default::default(),
            // The live part; the caller adds the figures kept over time.
            outputs: self
                .outputs
                .iter()
                .map(|(id, w)| OutputStats {
                    endpoint: id.clone(),
                    queue_length: w.waiting(),
                    // Judged on the bounded queue: delayed messages are not a backlog.
                    state: Congestion::of(w.depth(), w.oldest_age_us()),
                    oldest_age_us: w.oldest_age_us(),
                    ..Default::default()
                })
                .collect(),
            queues: QueueStats {
                ingress_capacity: INGRESS_CAPACITY,
                ingress_high_water: self.ingress_high_water.load(Ordering::Relaxed),
                output_capacity: super::OUTPUT_CAPACITY,
                output_high_water: self.telemetry.output_high_water.load(Ordering::Relaxed),
            },
            errors: d.errors.iter().cloned().collect(),
            recorder,
            active_notes: self.notes.len(),
            virtual_provider,
            published_ports: published,
            config: self.config.clone(),
            load_warning: self.load_warning.clone(),
            stale_devices,
        }
    }
}
