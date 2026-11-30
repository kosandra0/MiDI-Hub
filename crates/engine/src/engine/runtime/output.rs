//! One worker per open output: bounded queue, optional delay, ordered sends.
use super::{Telemetry, OUTPUT_CAPACITY};
use crate::backend::OutputConnection;
use crate::core::{Message, MessageClass};
use crate::engine::monitor::RowKind;
use crossbeam_channel::{bounded, unbounded, Receiver, RecvTimeoutError, Sender};
use std::collections::{BinaryHeap, HashMap};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Upper bound on messages waiting out a delay.
const MAX_PENDING: usize = 16_384;
/// Absolute ceiling of the channel, releases included. Every note of every
/// channel held by several keys stays well below it; only a driver call that
/// never returns, with Panic pressed again and again, can reach it.
const HARD_LIMIT: usize = 65_536;
const SLOW_SEND: Duration = Duration::from_millis(5);

#[derive(Clone)]
pub(crate) struct Outgoing {
    pub route: String,
    pub message: Message,
    /// Receive time, for latency. `None` for engine-generated messages.
    pub received: Option<Instant>,
    pub due: Instant,
    /// Set when handed to the worker.
    pub queued_at: Instant,
}

enum Command {
    /// A message and its position in this output's order.
    Send(Outgoing, u64),
    /// Discard this route's messages that are still waiting out a delay.
    CancelDelayed {
        route: String,
    },
    Shutdown,
}

/// State the engine can change without waiting for a busy worker.
#[derive(Default)]
struct Shared {
    /// Messages handed over and not yet taken by the worker.
    queued: AtomicUsize,
    high_water: AtomicUsize,
    /// When the message being sent became due, in microseconds after `born`
    /// (plus one); zero while nothing is being sent.
    in_flight: AtomicU64,
    born: OnceLock<Instant>,
    /// Messages the worker has taken from the channel and not yet sent,
    /// including ones waiting out a route delay.
    held: AtomicUsize,
    /// Bumped on every emergency stop, so the worker only locks when needed.
    version: AtomicU64,
    cuts: Mutex<Cuts>,
}

/// Messages ordered before these positions are dropped instead of sent.
#[derive(Default, Clone)]
struct Cuts {
    all: u64,
    routes: HashMap<String, u64>,
}

impl Cuts {
    /// Panic drops everything older (it silences the channels itself). Stopping
    /// one route keeps its releases, which nothing else would send again.
    fn drops(&self, route: &str, order: u64, message: &Message) -> bool {
        order < self.all || (!releases(message) && self.routes.get(route).is_some_and(|c| order < *c))
    }
}

/// Whether a message only ever silences something.
fn releases(m: &Message) -> bool {
    match m.class() {
        MessageClass::NoteOff => true,
        MessageClass::ControlChange => (m.data1() == 64 && m.data2() < 64) || matches!(m.data1(), 120 | 123),
        _ => false,
    }
}

struct Pending {
    order: u64,
    item: Outgoing,
}
impl PartialEq for Pending {
    fn eq(&self, other: &Self) -> bool {
        self.order == other.order
    }
}
impl Eq for Pending {}
impl PartialOrd for Pending {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Pending {
    /// Reversed: the heap yields the earliest due, then first queued.
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (other.item.due, other.order).cmp(&(self.item.due, self.order))
    }
}

pub(crate) struct OutputWorker {
    tx: Sender<Command>,
    done: Receiver<()>,
    shared: Arc<Shared>,
    order: AtomicU64,
}

impl OutputWorker {
    pub fn spawn(endpoint: String, connection: Box<dyn OutputConnection>, telemetry: Arc<Telemetry>) -> std::io::Result<Self> {
        // The channel is bounded by hand: ordinary messages stop at
        // OUTPUT_CAPACITY, while releases and stops always get in. The engine
        // thread therefore never waits for a slow device.
        let (tx, rx) = unbounded();
        let (done_tx, done) = bounded(1);
        let shared = Arc::new(Shared::default());
        let _ = shared.born.set(Instant::now());
        let theirs = shared.clone();
        std::thread::Builder::new().name("midi-out".into()).spawn(move || {
            super::raise_thread_priority();
            run(endpoint, connection, rx, theirs, telemetry);
            let _ = done_tx.send(());
        })?;
        Ok(OutputWorker { tx, done, shared, order: AtomicU64::new(1) })
    }

    fn push(&self, mut item: Outgoing) -> bool {
        item.queued_at = Instant::now();
        let depth = self.shared.queued.fetch_add(1, Ordering::AcqRel) + 1;
        self.shared.high_water.fetch_max(depth, Ordering::Relaxed);
        let order = self.order.fetch_add(1, Ordering::Relaxed);
        self.tx.send(Command::Send(item, order)).is_ok()
    }
    /// False if the queue is full (the message is dropped, never blocked on).
    pub fn try_send(&self, item: Outgoing) -> bool {
        self.depth() < OUTPUT_CAPACITY && self.push(item)
    }
    pub fn depth(&self) -> usize {
        self.shared.queued.load(Ordering::Acquire)
    }
    /// Everything not yet sent, for diagnostics. The drop limit applies to
    /// [`OutputWorker::depth`] only.
    pub fn waiting(&self) -> usize {
        self.depth() + self.shared.held.load(Ordering::Acquire)
    }
    /// How overdue the message being sent is; zero when nothing is being sent.
    pub fn oldest_age_us(&self) -> u64 {
        match (self.shared.in_flight.load(Ordering::Acquire), self.shared.born.get()) {
            (0, _) | (_, None) => 0,
            (at, Some(born)) => (born.elapsed().as_micros() as u64).saturating_sub(at - 1),
        }
    }
    /// The release of a note this output accepted: never refused, so a full
    /// queue cannot strand it. Bounded by the number of accepted notes.
    pub fn send_release(&self, item: Outgoing) -> bool {
        self.depth() < HARD_LIMIT && self.push(item)
    }
    /// Note Offs, pedal releases and panic messages: never refused, and kept in
    /// order behind whatever is still going to be sent.
    pub fn send_cleanup(&self, route: &str, message: Message) -> bool {
        let now = Instant::now();
        self.depth() < HARD_LIMIT
            && self.push(Outgoing { route: route.into(), message, received: None, due: now, queued_at: now })
    }
    /// Emergency stop (panic, breaker): everything handed over so far is
    /// dropped, including what the worker already holds. Takes effect after the
    /// message being sent right now.
    pub fn cancel(&self, route: Option<&str>) {
        let before = self.order.load(Ordering::Relaxed);
        {
            let mut cuts = self.shared.cuts.lock().unwrap_or_else(|e| e.into_inner());
            match route {
                Some(r) => {
                    cuts.routes.insert(r.to_string(), before);
                }
                None => *cuts = Cuts { all: before, routes: HashMap::new() },
            }
        }
        self.shared.version.fetch_add(1, Ordering::Release);
    }
    /// Ordinary release or route stop: only messages waiting out a delay go.
    pub fn cancel_delayed(&self, route: &str) {
        let _ = self.tx.send(Command::CancelDelayed { route: route.to_string() });
    }
    /// Flush due messages, drop delayed ones, close the device. False on timeout
    /// (the thread is then abandoned rather than hanging the engine).
    pub fn shutdown(self, timeout: Duration) -> bool {
        self.tx.send(Command::Shutdown).is_ok() && self.done.recv_timeout(timeout).is_ok()
    }
}

fn run(
    endpoint: String,
    mut connection: Box<dyn OutputConnection>,
    rx: Receiver<Command>,
    shared: Arc<Shared>,
    telemetry: Arc<Telemetry>,
) {
    let mut pending: BinaryHeap<Pending> = BinaryHeap::new();
    let (mut seen, mut cuts) = (0u64, Cuts::default());
    loop {
        // Take everything already queued, then send what is due.
        let command = match pending.peek() {
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(p) => rx.recv_timeout(p.item.due.saturating_duration_since(Instant::now())),
        };
        let mut stop = false;
        let mut next = match command {
            Ok(c) => Some(c),
            Err(RecvTimeoutError::Disconnected) => {
                stop = true;
                None
            }
            Err(RecvTimeoutError::Timeout) => None,
        };
        // Drain what is already queued before sending, to limit wake-ups.
        let mut taken = 0;
        while let Some(command) = next.take() {
            match command {
                Command::Send(item, order) => {
                    shared.queued.fetch_sub(1, Ordering::AcqRel);
                    if pending.len() >= MAX_PENDING && !releases(&item.message) {
                        let mut d = telemetry.data();
                        d.counters.messages_queue_overflow_total += 1;
                        d.route(&item.route).overflow += 1;
                    } else {
                        pending.push(Pending { order, item });
                    }
                }
                Command::CancelDelayed { route } => {
                    let now = Instant::now();
                    pending.retain(|p| p.item.route != route || p.item.due <= now)
                }
                Command::Shutdown => stop = true,
            }
            taken += 1;
            if !stop && taken < 64 {
                next = rx.try_recv().ok();
            }
        }
        while pending.peek().is_some_and(|p| p.item.due <= Instant::now()) {
            let Some(Pending { item, order }) = pending.pop() else { break };
            let version = shared.version.load(Ordering::Acquire);
            if version != seen {
                seen = version;
                cuts = shared.cuts.lock().unwrap_or_else(|e| e.into_inner()).clone();
                pending.retain(|p| !cuts.drops(&p.item.route, p.order, &p.item.message));
            }
            if !cuts.drops(&item.route, order, &item.message) {
                shared.held.store(pending.len(), Ordering::Release);
                if let Some(born) = shared.born.get() {
                    let due = item.queued_at.max(item.due).saturating_duration_since(*born);
                    shared.in_flight.store(due.as_micros() as u64 + 1, Ordering::Release);
                }
                send(&endpoint, connection.as_mut(), item, shared.high_water.load(Ordering::Relaxed), &telemetry);
                shared.in_flight.store(0, Ordering::Release);
            }
        }
        if stop {
            break;
        }
    }
}

fn send(endpoint: &str, connection: &mut dyn OutputConnection, item: Outgoing, high_water: usize, telemetry: &Telemetry) {
    let route = (!item.route.is_empty()).then_some(item.route.as_str());
    let start = Instant::now();
    let result = connection.send(&item.message);
    let took = start.elapsed();
    // One lock for everything this send has to record.
    let mut d = telemetry.data();
    let o = d.output(endpoint);
    o.sends += 1;
    o.slow_sends += u64::from(took > SLOW_SEND);
    o.queue_high_water = high_water;
    o.wait.push(start.saturating_duration_since(item.queued_at.max(item.due)).as_micros() as u64);
    o.send.push(took.as_micros() as u64);
    match result {
        Ok(()) => {
            {
                d.counters.messages_sent_total += 1;
                if let Some(r) = route {
                    d.route(r).sent += 1;
                    if d.failing.remove(r) {
                        d.revision += 1;
                    }
                    // Latency excludes any user-configured delay.
                    if let Some(received) = item.received {
                        let delay = item.due.saturating_duration_since(received);
                        let us = received.elapsed().saturating_sub(delay).as_micros() as u64;
                        d.latency_for(r, us);
                    }
                }
            }
            drop(d);
            telemetry.row(RowKind::Egress, endpoint, route, Some(&item.message), "sent");
        }
        Err(mut error) => {
            {
                d.counters.messages_send_failed_total += 1;
                d.output(endpoint).failed += 1;
                if let Some(r) = route {
                    d.route(r).failed += 1;
                    if d.failing.insert(r.to_string()) {
                        d.revision += 1;
                    }
                }
            }
            drop(d);
            telemetry.row(RowKind::Error, endpoint, route, Some(&item.message), "send failed");
            error.route_id = route.map(str::to_string);
            telemetry.error(error);
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadPriority, THREAD_PRIORITY_HIGHEST};

    struct Probe(Sender<i32>);

    impl OutputConnection for Probe {
        fn send(&mut self, _: &Message) -> crate::core::Result<()> {
            // SAFETY: reads the priority of the calling thread through its pseudo handle.
            let _ = self.0.send(unsafe { GetThreadPriority(GetCurrentThread()) });
            Ok(())
        }
    }

    /// A driver call that never returns must not let memory grow without end,
    /// even though releases are accepted past the ordinary limit.
    #[test]
    fn a_hung_driver_cannot_grow_the_queue_without_end() {
        struct Hung(Receiver<()>);
        impl OutputConnection for Hung {
            fn send(&mut self, _: &Message) -> crate::core::Result<()> {
                let _ = self.0.recv_timeout(Duration::from_secs(30));
                Ok(())
            }
        }
        let (release, blocked) = bounded::<()>(1);
        let telemetry = Arc::new(Telemetry::new(None, None));
        let worker = OutputWorker::spawn("hung".into(), Box::new(Hung(blocked)), telemetry).expect("worker");
        let off = Message::new(&[0x80, 60, 0]).expect("note off");
        // Far more than every held note on every channel could ever need.
        let accepted = (0..200_000).filter(|_| worker.send_cleanup("", off.clone())).count();
        assert!(accepted < 200_000, "nothing was refused");
        assert!(accepted >= 40_000, "legitimate releases must always fit: {accepted}");
        assert!(worker.waiting() <= HARD_LIMIT + 64);
        drop(release);
        worker.cancel(None);
        let _ = worker.shutdown(Duration::from_secs(5));
    }

    /// Forwarding must keep running when other programs saturate the processor.
    #[test]
    fn midi_output_runs_above_normal_priority() {
        let (tx, rx) = bounded(1);
        let telemetry = Arc::new(Telemetry::new(None, None));
        let worker = OutputWorker::spawn("probe".into(), Box::new(Probe(tx)), telemetry).expect("worker");
        let message = Message::new(&[0x90, 60, 100]).expect("note on");
        assert!(worker.send_cleanup("", message));
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(THREAD_PRIORITY_HIGHEST));
        assert!(worker.shutdown(Duration::from_secs(5)));
    }
}
