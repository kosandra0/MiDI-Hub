//! The public build's situation, on real Windows MIDI (ignored by default):
//! MIDI Hub has only WinMM; the ports come from another program
//! (`loopback_host`, standing in for loopMIDI) and `midi_probe` plays the
//! sending and receiving applications.
//!
//!   cargo build --release -p midi-hub-engine --example midi_probe
//!   cargo build --release -p midi-hub-provider-tevirtualmidi --example loopback_host
//!   cargo test --release -p midi-hub-provider-tevirtualmidi --test public_path -- --ignored --nocapture --test-threads=1
use midi_hub_engine::backend::winmm::WinMmBackend;
use midi_hub_engine::core::Direction;
use midi_hub_engine::engine::route::Route;
use midi_hub_engine::engine::runtime::{Engine, EngineOptions, RouteState, Snapshot};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn example(name: &str) -> PathBuf {
    let mut p = std::env::current_exe().unwrap();
    p.pop();
    p.pop();
    p.push("examples");
    p.push(format!("{name}.exe"));
    assert!(p.exists(), "build the {name} example first");
    p
}

fn probe(args: &[&str]) -> String {
    let out = Command::new(example("midi_probe")).args(args).output().unwrap();
    assert!(out.status.success(), "probe {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn spawn_ready(mut command: Command) -> (Child, BufReader<ChildStdout>) {
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert_eq!(line.trim(), "ready");
    (child, reader)
}

struct Host(Child);
impl Host {
    fn start(names: &[String]) -> Host {
        let mut c = Command::new(example("loopback_host"));
        c.args(names);
        Host(spawn_ready(c).0)
    }
    /// Abrupt removal, as when a device is unplugged.
    fn unplug(mut self) {
        self.0.kill().unwrap();
        self.0.wait().unwrap();
    }
}
impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn listen(name: &str, count: usize) -> (Child, BufReader<ChildStdout>) {
    let mut c = Command::new(example("midi_probe"));
    c.args(["listen", name, &count.to_string(), "10000"]);
    spawn_ready(c)
}
fn received(mut listener: (Child, BufReader<ChildStdout>)) -> Vec<String> {
    let lines: Vec<String> = (&mut listener.1).lines().map(Result::unwrap).collect();
    assert!(listener.0.wait().unwrap().success(), "listener timed out after {lines:?}");
    lines
}

fn engine() -> Arc<Engine> {
    Engine::start(EngineOptions {
        config_dir: None,
        backends: vec![Box::new(WinMmBackend::new())],
        power_events: false,
        port_verifier: Some(Box::new(|| {
            Ok(probe(&["list"]).lines().filter_map(|l| l.split_once('\t')).map(|l| l.1.to_string()).collect())
        })),
        on_change: None,
    })
    .unwrap()
}

#[track_caller]
fn wait(engine: &Engine, what: &str, ready: impl Fn(&Snapshot) -> bool) -> Snapshot {
    let start = Instant::now();
    loop {
        let s = engine.snapshot().unwrap();
        if ready(&s) {
            return s;
        }
        let states: Vec<_> = s.routes.iter().map(|r| (r.state, r.detail.clone())).collect();
        assert!(start.elapsed() < Duration::from_secs(10), "timed out waiting for {what}: {states:?}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn resumes(engine: &Engine, ready: impl Fn(&Snapshot) -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(8) {
        if ready(&engine.snapshot().unwrap()) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    false
}

fn route(engine: &Engine, name: &str, from: &str, to: &str, allow_cycle: bool) -> String {
    // Windows can take a moment to list new ports; the engine is notified.
    let s = wait(engine, "ports to be listed", |s| {
        [(from, Direction::Source), (to, Direction::Destination)]
            .iter()
            .all(|(n, d)| s.endpoints.iter().any(|e| e.endpoint.name == *n && e.endpoint.direction == *d))
    });
    let end = |n: &str, d: Direction| {
        s.endpoints.iter().find(|e| e.endpoint.name == n && e.endpoint.direction == d).expect(n).endpoint.to_ref()
    };
    let mut r = Route::new(name, end(from, Direction::Source), end(to, Direction::Destination));
    r.id = String::new();
    r.allow_cycle = allow_cycle;
    engine.save_route(r).unwrap().id
}

fn names(label: &str) -> Vec<String> {
    let tag = std::process::id() % 100_000;
    ["Src", "A", "B"].iter().map(|n| format!("MH{label} {tag} {n}")).collect()
}

#[test]
#[ignore = "requires the teVirtualMIDI driver"]
fn fan_out_preserves_notes_and_channels_and_survives_unplug() {
    let n = names("Pub");
    let host = Host::start(&n);
    let engine = engine();
    let ids = [route(&engine, "a", &n[0], &n[1], false), route(&engine, "b", &n[0], &n[2], false)];
    wait(&engine, "routes", |s| s.routes.iter().all(|r| r.state == RouteState::Active));

    // Note On, Note Off and velocity-zero Note Off on channels 1, 10 and 16.
    let messages = ["90 3C 64", "80 3C 40", "99 24 7F", "99 24 00", "9F 7F 01", "8F 7F 00", "B9 40 7F", "B9 40 00"];
    let (a, b) = (listen(&n[1], messages.len()), listen(&n[2], messages.len()));
    let mut args = vec!["send", n[0].as_str()];
    args.extend(messages);
    probe(&args);
    assert_eq!(received(a), messages);
    assert_eq!(received(b), messages);

    // Remove the devices while a note is held.
    probe(&["send", &n[0], "90 40 64"]);
    wait(&engine, "held note", |s| s.active_notes == 2);
    host.unplug();
    let s = wait(&engine, "unplug detected", |s| s.routes.iter().all(|r| r.state == RouteState::Unresolved));
    assert_eq!(s.active_notes, 0);
    assert!(!s.endpoints.iter().any(|e| n.contains(&e.endpoint.name)), "removed devices must not stay listed");

    // Plug them back in. Either the routes resume, or Windows keeps this
    // process's list stale and MIDI Hub says exactly which device needs a restart.
    let _host = Host::start(&n);
    let all_active = |s: &Snapshot| ids.iter().all(|i| s.routes.iter().any(|r| &r.id == i && r.state == RouteState::Active));
    if resumes(&engine, all_active) {
        println!("RESULT reconnect: resumed without restart");
        let (a, b) = (listen(&n[1], 2), listen(&n[2], 2));
        probe(&["send", &n[0], "92 30 20", "82 30 00"]);
        let (a, b) = (received(a), received(b));
        assert_eq!((&a, &b), (&vec!["92 30 20".to_string(), "82 30 00".to_string()], &a.clone()), "A and B after reconnect");
    } else {
        // Nothing is claimed while changes are still being worked through.
        let mut hidden = engine.check_stale_devices().unwrap();
        for _ in 0..30 {
            if !hidden.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
            hidden = engine.check_stale_devices().unwrap();
        }
        println!("RESULT reconnect: restart required for {hidden:?}");
        let s = engine.snapshot().unwrap();
        assert_eq!(s.stale_devices, hidden);
        // Every unresolved route is explained: hidden by Windows, or a present
        // device of the same name is offered for the user to choose.
        let offered = s.routes.iter().any(|r| !r.source_candidates.is_empty() || !r.destination_candidates.is_empty());
        assert!(!hidden.is_empty() || offered, "an unresolved route must be explained");
    }
    engine.shutdown();
}

#[test]
#[ignore = "requires the teVirtualMIDI driver"]
fn real_feedback_loop_trips_the_breaker() {
    let n = names("Loop");
    let _host = Host::start(&n);
    let engine = engine();
    // Default limits: this is what a user gets.
    let healthy = route(&engine, "healthy", &n[0], &n[2], false);
    // A's echo is sent straight back into A: an endless loop through Windows.
    let looped = route(&engine, "loop", &n[1], &n[1], true);
    probe(&["send", &n[1], "B0 01 01"]);
    let s = wait(&engine, "breaker", |s| s.counters.feedback_breaker_trips_total == 1);
    assert!(s.routes.iter().any(|r| r.id == looped && r.state == RouteState::Tripped));
    assert!(s.routes.iter().any(|r| r.id == healthy && r.state == RouteState::Active));
    std::thread::sleep(Duration::from_millis(1500));
    let first = engine.snapshot().unwrap().counters.messages_received_total;
    std::thread::sleep(Duration::from_millis(1000));
    let second = engine.snapshot().unwrap().counters;
    println!("loop stopped after {first} messages; overflow {}", second.messages_queue_overflow_total);
    assert_eq!(first, second.messages_received_total, "traffic must die out");
    assert!(first < 3000);
    let listener = listen(&n[2], 1);
    probe(&["send", &n[0], "90 01 01"]);
    assert_eq!(received(listener), ["90 01 01"]);
    engine.shutdown();
}

/// Reconnect rate for a single device, the usual case of unplugging a keyboard.
#[test]
#[ignore = "requires the teVirtualMIDI driver"]
fn single_device_reconnect_rate() {
    let n = vec![names("One")[0].clone()];
    let mut host = Host::start(&n);
    let engine = engine();
    let id = route(&engine, "one", &n[0], &n[0], true);
    let active = |s: &Snapshot| s.routes.iter().any(|r| r.id == id && r.state == RouteState::Active);
    let mut resumed = 0;
    for _ in 0..8 {
        wait(&engine, "active before unplug", active);
        host.unplug();
        wait(&engine, "unplug", |s| s.routes[0].state == RouteState::Unresolved);
        host = Host::start(&n);
        if !resumes(&engine, active) {
            println!("RESULT single: restart required for {:?}", engine.check_stale_devices().unwrap());
            break;
        }
        resumed += 1;
    }
    println!("RESULT single: resumed {resumed} of 8");
    drop(host);
    engine.shutdown();
}
