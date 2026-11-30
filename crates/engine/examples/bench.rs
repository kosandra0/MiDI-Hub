//! Reproducible routing benchmark on an in-memory backend. It opens no Windows
//! MIDI device, so it can run while other MIDI programs are in use.
//!
//!   cargo run --release -p midi-hub-engine --example bench -- [scenario letters]
//!
//! Latency is measured outside the engine: the time from handing a message to
//! the engine until the in-memory output is asked to send it.
use midi_hub_engine::backend::*;
use midi_hub_engine::core::*;
use midi_hub_engine::engine::filter::Criteria;
use midi_hub_engine::engine::mapping::{Action, MappingRule};
use midi_hub_engine::engine::route::Route;
use midi_hub_engine::engine::runtime::{set_forwarding_priority, Engine, EngineOptions};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Shared {
    sinks: HashMap<String, EventSink>,
    /// Send times per output, in send order.
    sent: HashMap<String, Arc<Mutex<Vec<Instant>>>>,
    /// Time each output's driver call takes.
    delay: HashMap<String, Duration>,
}

#[derive(Clone)]
struct Bench {
    inputs: usize,
    outputs: usize,
    shared: Arc<Mutex<Shared>>,
}

struct In;
impl InputConnection for In {}
struct Out {
    times: Arc<Mutex<Vec<Instant>>>,
    delay: Option<Duration>,
}
impl OutputConnection for Out {
    fn send(&mut self, _: &Message) -> Result<()> {
        if let Some(d) = self.delay {
            std::thread::sleep(d);
        }
        self.times.lock().unwrap().push(Instant::now());
        Ok(())
    }
}

impl MidiBackend for Bench {
    fn id(&self) -> &'static str {
        "bench"
    }
    fn status(&self) -> BackendStatus {
        BackendStatus {
            id: "bench".into(),
            name: "Bench".into(),
            state: "ready".into(),
            detail: String::new(),
            version: None,
            capabilities: None,
        }
    }
    fn enumerate(&mut self) -> Result<Vec<Endpoint>> {
        let make = |id: String, direction| Endpoint {
            name: id.clone(),
            id,
            backend: "bench".into(),
            direction,
            kind: EndpointKind::System,
            ambiguous: false,
        };
        Ok((0..self.inputs)
            .map(|i| make(format!("bench:in:{i}"), Direction::Source))
            .chain((0..self.outputs).map(|i| make(format!("bench:out:{i}"), Direction::Destination)))
            .collect())
    }
    fn open_input(&mut self, id: &str, _: InputOptions, sink: EventSink) -> Result<Box<dyn InputConnection>> {
        self.shared.lock().unwrap().sinks.insert(id.into(), sink);
        Ok(Box::new(In))
    }
    fn open_output(&mut self, id: &str) -> Result<Box<dyn OutputConnection>> {
        let mut s = self.shared.lock().unwrap();
        let delay = s.delay.get(id).copied();
        let times = s.sent.entry(id.into()).or_default().clone();
        Ok(Box::new(Out { times, delay }))
    }
    fn watch(&mut self, _: ChangeSink) -> bool {
        false
    }
}

#[cfg(windows)]
mod sys {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentThread, GetProcessTimes, GetThreadTimes};
    fn ms(t: FILETIME) -> f64 {
        ((u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)) as f64 / 10_000.0
    }
    fn zero() -> FILETIME {
        FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }
    }
    pub fn process_cpu_ms() -> f64 {
        let (mut a, mut b, mut k, mut u) = (zero(), zero(), zero(), zero());
        // SAFETY: pseudo handle and valid out pointers.
        unsafe { GetProcessTimes(GetCurrentProcess(), &mut a, &mut b, &mut k, &mut u) };
        ms(k) + ms(u)
    }
    pub fn thread_cpu_ms() -> f64 {
        let (mut a, mut b, mut k, mut u) = (zero(), zero(), zero(), zero());
        // SAFETY: pseudo handle and valid out pointers.
        unsafe { GetThreadTimes(GetCurrentThread(), &mut a, &mut b, &mut k, &mut u) };
        ms(k) + ms(u)
    }
    /// (private MB, working set MB)
    pub fn memory_mb() -> (f64, f64) {
        // SAFETY: a zeroed struct of the stated size is a valid out buffer.
        unsafe {
            let mut c: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
            c.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
            K32GetProcessMemoryInfo(
                GetCurrentProcess(),
                (&mut c as *mut PROCESS_MEMORY_COUNTERS_EX).cast::<PROCESS_MEMORY_COUNTERS>(),
                c.cb,
            );
            (c.PrivateUsage as f64 / 1048576.0, c.WorkingSetSize as f64 / 1048576.0)
        }
    }
}

#[derive(Clone, Copy)]
enum Traffic {
    Notes,
    Controllers,
    ClockAndSensing,
}

struct Plan {
    name: &'static str,
    inputs: usize,
    /// (input index, output index) per route.
    routes: Vec<(usize, usize)>,
    mapped: bool,
    traffic: Traffic,
    /// Messages per second per input; 0 sends as fast as possible.
    rate: u32,
    count: usize,
    slow: Option<(usize, Duration)>,
    busy_threads: usize,
    panic_during: bool,
    /// Ask for a status snapshot this often, as the window does.
    poll_ms: u64,
    monitor: bool,
}

fn plan(name: &'static str, outputs: usize, rate: u32, seconds: u32) -> Plan {
    Plan {
        name,
        inputs: 1,
        routes: (0..outputs).map(|o| (0, o)).collect(),
        mapped: false,
        traffic: Traffic::Notes,
        rate,
        count: (rate * seconds) as usize,
        slow: None,
        busy_threads: 0,
        panic_during: false,
        poll_ms: 0,
        monitor: true,
    }
}

fn message(traffic: Traffic, i: usize) -> Message {
    let note = 36 + ((i / 2) % 48) as u8;
    match traffic {
        Traffic::Notes if i.is_multiple_of(2) => Message::note_on(0, note, 1 + (i % 127) as u8),
        Traffic::Notes => Message::note_off(0, note, 0),
        Traffic::Controllers => Message::control_change(0, 1 + (i % 60) as u8, (i % 128) as u8),
        Traffic::ClockAndSensing => Message::new(if i % 10 == 9 { &[0xFE] } else { &[0xF8] }).unwrap(),
    }
}

fn percentile(sorted: &[u64], p: usize) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    sorted[(sorted.len() * p).div_ceil(100).max(1) - 1]
}

fn run(p: &Plan, priority: i32) {
    set_forwarding_priority(priority);
    let outputs = p.routes.iter().map(|r| r.1 + 1).max().unwrap_or(0);
    let bench = Bench { inputs: p.inputs, outputs, shared: Default::default() };
    if let Some((o, d)) = p.slow {
        bench.shared.lock().unwrap().delay.insert(format!("bench:out:{o}"), d);
    }
    let engine = Engine::start(EngineOptions {
        config_dir: None,
        backends: vec![Box::new(bench.clone())],
        power_events: false,
        port_verifier: None,
        on_change: None,
    })
    .unwrap();
    let mut settings = engine.snapshot().unwrap().config.settings;
    settings.rate_limit_per_sec = 100_000; // measure routing, not the breaker
    settings.monitor_enabled = p.monitor;
    engine.save_settings(settings).unwrap();
    let end = |id: String| EndpointRef { name: id.clone(), id };
    for (n, &(i, o)) in p.routes.iter().enumerate() {
        let mut r = Route::new(&format!("r{n}"), end(format!("bench:in:{i}")), end(format!("bench:out:{o}")));
        r.id = String::new();
        if p.mapped {
            r.mappings = vec![
                MappingRule::simple(Action::Transpose { semitones: n as i16 as _ }),
                MappingRule::simple(Action::ScaleVelocity { factor: 0.9, offset: 2, min: 1, max: 127 }),
                MappingRule::simple(Action::SetChannel { channel: (n % 16) as u8 + 1 }),
            ];
            r.filter.rules.push(midi_hub_engine::engine::filter::FilterRule {
                id: "f".into(),
                name: "clock".into(),
                enabled: true,
                action: midi_hub_engine::engine::filter::FilterAction::Block,
                criteria: Criteria { classes: vec![MessageClass::SystemRealTime], ..Default::default() },
            });
        }
        engine.save_route(r).unwrap();
    }
    let sinks: Vec<EventSink> =
        (0..p.inputs).map(|i| bench.shared.lock().unwrap().sinks[&format!("bench:in:{i}")].clone()).collect();
    std::thread::sleep(Duration::from_millis(200));

    let stop = Arc::new(AtomicBool::new(false));
    let busy: Vec<_> = (0..p.busy_threads)
        .map(|_| {
            let stop = stop.clone();
            std::thread::spawn(move || {
                let mut x = 0u64;
                while !stop.load(Ordering::Relaxed) {
                    x = std::hint::black_box(x.wrapping_mul(31).wrapping_add(7));
                }
            })
        })
        .collect();

    let poller = (p.poll_ms > 0).then(|| {
        let (engine, stop, every) = (engine.clone(), stop.clone(), Duration::from_millis(p.poll_ms));
        std::thread::spawn(move || {
            let mut took = vec![];
            while !stop.load(Ordering::Relaxed) {
                let t = Instant::now();
                engine.snapshot().unwrap();
                took.push(t.elapsed().as_micros() as u64);
                std::thread::sleep(every);
            }
            took.sort_unstable();
            took
        })
    });

    #[cfg(windows)]
    let (cpu0, own0) = (sys::process_cpu_ms(), sys::thread_cpu_ms());
    let mut injected: Vec<Vec<Instant>> = vec![Vec::with_capacity(p.count); p.inputs];
    let started = Instant::now();
    let mut panic_ms = None;
    if p.rate == 0 && p.count == 0 {
        std::thread::sleep(Duration::from_secs(10));
    }
    let mut i = 0;
    while i < p.count {
        // Everything due by now is sent, then the injector sleeps about 1 ms.
        let due =
            if p.rate == 0 { p.count } else { ((started.elapsed().as_secs_f64() * f64::from(p.rate)) as usize + 1).min(p.count) };
        while i < due {
            for (n, sink) in sinks.iter().enumerate() {
                let now = Instant::now();
                injected[n].push(now);
                sink(Inbound::Message(MidiEvent::new(format!("bench:in:{n}"), message(p.traffic, i))));
            }
            i += 1;
        }
        if p.panic_during && panic_ms.is_none() && i > p.count / 2 {
            let t = Instant::now();
            engine.panic(None).unwrap();
            panic_ms = Some(t.elapsed().as_secs_f64() * 1000.0);
        }
        if p.rate != 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    let inject_time = started.elapsed();
    #[cfg(windows)]
    let own_cpu = sys::thread_cpu_ms() - own0;
    // Wait until deliveries stop growing.
    let delivered = || -> usize { bench.shared.lock().unwrap().sent.values().map(|v| v.lock().unwrap().len()).sum() };
    let mut last = usize::MAX;
    let deadline = Instant::now() + Duration::from_secs(30);
    while delivered() != last && Instant::now() < deadline {
        last = delivered();
        std::thread::sleep(Duration::from_millis(300));
    }
    let elapsed = started.elapsed();
    #[cfg(windows)]
    let cpu = sys::process_cpu_ms() - cpu0;
    stop.store(true, Ordering::Relaxed);
    busy.into_iter().for_each(|t| t.join().unwrap());
    let polls = poller.map(|t| t.join().unwrap());
    let snapshot = engine.snapshot().unwrap();

    // The k-th send on an output belongs to the k-th message of its input, as
    // long as that output lost nothing; outputs with losses report counts only.
    let mut latency = vec![];
    let mut lossy = 0;
    let mut total_sent = 0;
    for &(input, o) in &p.routes {
        let times = bench.shared.lock().unwrap().sent[&format!("bench:out:{o}")].lock().unwrap().clone();
        total_sent += times.len();
        if p.panic_during {
            continue;
        }
        if times.len() == injected[input].len() {
            if p.slow.map(|s| s.0) != Some(o) {
                latency.extend(times.iter().zip(&injected[input]).map(|(s, r)| s.duration_since(*r).as_micros() as u64));
            }
        } else {
            lossy += 1;
        }
    }
    latency.sort_unstable();
    let c = &snapshot.counters;
    #[cfg(windows)]
    let (private, working) = sys::memory_mb();
    println!(
        "| {} | {} | {} | {} | {:.0} | {} | {} | {} | {} | {} | {} | {} | {} | {:.0} | {:.0} | {:.1} | {:.1} |{}",
        p.name,
        priority,
        p.count * p.inputs,
        total_sent,
        (p.count * p.inputs) as f64 / inject_time.as_secs_f64().max(0.001),
        percentile(&latency, 50),
        percentile(&latency, 95),
        percentile(&latency, 99),
        latency.last().copied().unwrap_or(0),
        snapshot.queues.ingress_high_water,
        snapshot.queues.output_high_water,
        c.messages_queue_overflow_total,
        lossy,
        cpu,
        cpu - own_cpu,
        private,
        working,
        panic_ms.map(|m| format!(" panic call {m:.0} ms")).unwrap_or_default()
            + &polls
                .map(|t| format!(" snapshot calls {}: p50 {} us, p99 {} us", t.len(), percentile(&t, 50), percentile(&t, 99)))
                .unwrap_or_default(),
    );
    let _ = elapsed;
    if p.count > 0 {
        let t = &snapshot.stages;
        let worst =
            |f: fn(&midi_hub_engine::engine::runtime::OutputStats) -> u64| snapshot.outputs.iter().map(f).max().unwrap_or(0);
        println!(
            "stages {} (prio {priority}): ingress wait p50/p99 {}/{} us; processing {}/{}; guard p99 {}; filter+mapping p99 {}; worst output wait p99 {} us, driver p99 {} us, slow sends {}",
            &p.name[..1],
            t.ingress_wait.median_us,
            t.ingress_wait.p99_us,
            t.processing.median_us,
            t.processing.p99_us,
            t.guard.p99_us,
            t.filter_and_mapping.p99_us,
            worst(|o| o.wait.p99_us),
            worst(|o| o.send.p99_us),
            snapshot.outputs.iter().map(|o| o.slow_sends).sum::<u64>(),
        );
    }
    engine.shutdown();
}

fn main() {
    let wanted: String = std::env::args().nth(1).unwrap_or_else(|| "ABCDEFGHIJKLMNOPQ".into());
    println!("| scenario | prio | in | sent | in/s | p50 us | p95 us | p99 us | max us | ingress hw | output hw | overflow | lossy outputs | cpu ms | cpu ms w/o injector | private MB | WS MB |");
    println!("|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|");
    const HIGHEST: i32 = 2;
    for letter in wanted.chars() {
        let plans: Vec<(Plan, i32)> = match letter {
            'A' => vec![(Plan { count: 0, rate: 0, ..plan("A idle, 5 routes, 10 s", 5, 0, 0) }, HIGHEST)],
            'B' => vec![(plan("B 1 to 1, 500/s", 1, 500, 8), HIGHEST)],
            'C' => vec![(plan("C 1 to 3, 500/s", 3, 500, 8), HIGHEST)],
            'D' => vec![(plan("D 1 to 5, 500/s", 5, 500, 8), HIGHEST)],
            'E' => vec![(
                Plan {
                    inputs: 4,
                    routes: (0..4).map(|i| (i, i)).collect(),
                    ..plan("E 4 inputs to 4 outputs, 250/s each", 4, 250, 8)
                },
                HIGHEST,
            )],
            'F' => vec![(plan("F notes 1 to 3, 2000/s", 3, 2000, 8), HIGHEST)],
            'G' => vec![(Plan { traffic: Traffic::Controllers, ..plan("G CC 1 to 3, 2000/s", 3, 2000, 8) }, HIGHEST)],
            'H' => {
                vec![(Plan { traffic: Traffic::ClockAndSensing, ..plan("H clock+sensing 1 to 5, 500/s", 5, 500, 8) }, HIGHEST)]
            }
            'J' => vec![(Plan { rate: 0, count: 1000, ..plan("J burst 1000 to 5", 5, 0, 0) }, HIGHEST)],
            'K' => vec![(Plan { rate: 0, count: 10_000, ..plan("K burst 10000 to 5", 5, 0, 0) }, HIGHEST)],
            'L' => vec![(Plan { mapped: true, ..plan("L 5 mapped+filtered routes, 500/s", 5, 500, 8) }, HIGHEST)],
            'M' => [0, 1, 2]
                .iter()
                .map(|&pr| (Plan { busy_threads: 2, ..plan("M 1 to 5, 500/s, 2 busy threads", 5, 500, 10) }, pr))
                .collect(),
            'N' => vec![(
                Plan { slow: Some((4, Duration::from_millis(5))), ..plan("N one output 5 ms slow, 500/s", 5, 500, 8) },
                HIGHEST,
            )],
            'O' => vec![(
                Plan {
                    slow: Some((4, Duration::from_millis(50))),
                    panic_during: true,
                    ..plan("O panic while one output is stuck", 5, 1000, 8)
                },
                HIGHEST,
            )],
            'P' => vec![(Plan { poll_ms: 100, ..plan("P 1 to 5, 2000/s, snapshot every 100 ms", 5, 2000, 10) }, HIGHEST)],
            'Q' => vec![
                (Plan { ..plan("Q 1 to 5, 2000/s, monitor on", 5, 2000, 10) }, HIGHEST),
                (Plan { monitor: false, ..plan("Q 1 to 5, 2000/s, monitor off", 5, 2000, 10) }, HIGHEST),
            ],
            _ => vec![],
        };
        for (p, priority) in plans {
            run(&p, priority);
        }
        if letter == 'I' {
            sysex();
        }
    }
}

/// SysEx of several sizes, one at a time.
fn sysex() {
    for size in [64usize, 1024, 16 * 1024, 65_536] {
        let bench = Bench { inputs: 1, outputs: 1, shared: Default::default() };
        let engine = Engine::start(EngineOptions {
            config_dir: None,
            backends: vec![Box::new(bench.clone())],
            power_events: false,
            port_verifier: None,
            on_change: None,
        })
        .unwrap();
        let end = |id: &str| EndpointRef { id: id.into(), name: id.into() };
        let mut r = Route::new("s", end("bench:in:0"), end("bench:out:0"));
        r.id = String::new();
        engine.save_route(r).unwrap();
        let sink = bench.shared.lock().unwrap().sinks["bench:in:0"].clone();
        let mut bytes = vec![0x11u8; size];
        bytes[0] = 0xF0;
        bytes[size - 1] = 0xF7;
        let mut latency = vec![];
        for n in 0..50 {
            let start = Instant::now();
            sink(Inbound::Message(MidiEvent::new("bench:in:0", Message::new(&bytes).unwrap())));
            loop {
                let t = bench.shared.lock().unwrap().sent["bench:out:0"].lock().unwrap().clone();
                if t.len() > n {
                    latency.push(t[n].duration_since(start).as_micros() as u64);
                    break;
                }
                if start.elapsed() > Duration::from_secs(5) {
                    println!("SysEx {size}: not delivered");
                    return;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        latency.sort_unstable();
        println!(
            "| I SysEx {size} bytes x50 | 2 | 50 | 50 | - | {} | {} | {} | {} | | | 0 | 0 | | | | |",
            percentile(&latency, 50),
            percentile(&latency, 95),
            percentile(&latency, 99),
            latency[49]
        );
        engine.shutdown();
    }
}
