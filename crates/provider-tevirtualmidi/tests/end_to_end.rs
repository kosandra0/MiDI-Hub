//! Real Windows end-to-end checks (ignored by default; needs the driver):
//!   cargo test -p midi-hub-provider-tevirtualmidi --release -- --ignored --nocapture
//!
//! A separate process (`midi_probe`) plays the part of other applications and
//! sees only what WinMM publishes. Only uniquely named temporary ports are used.
use midi_hub_engine::backend::winmm::WinMmBackend;
use midi_hub_engine::config::PortDef;
use midi_hub_engine::core::Direction;
use midi_hub_engine::engine::mapping::{Action, MappingRule};
use midi_hub_engine::engine::route::Route;
use midi_hub_engine::engine::runtime::{Engine, EngineOptions, RouteState};
use midi_hub_provider_tevirtualmidi::TeVirtualMidi;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;

fn probe_exe() -> PathBuf {
    // target/<profile>/deps/test.exe -> target/<profile>/examples/midi_probe.exe
    let mut p = std::env::current_exe().unwrap();
    p.pop();
    p.pop();
    p.push("examples");
    p.push("midi_probe.exe");
    assert!(p.exists(), "build it first: cargo build -p midi-hub-engine --example midi_probe");
    p
}

fn probe(args: &[&str]) -> String {
    let out = Command::new(probe_exe()).args(args).output().unwrap();
    assert!(out.status.success(), "probe {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

struct Listener(Child, BufReader<std::process::ChildStdout>);
impl Listener {
    fn start(name: &str, count: usize) -> Listener {
        let mut child =
            Command::new(probe_exe()).args(["listen", name, &count.to_string(), "10000"]).stdout(Stdio::piped()).spawn().unwrap();
        let mut reader = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert_eq!(line.trim(), "ready", "listener on {name} failed");
        Listener(child, reader)
    }
    fn finish(mut self) -> Vec<String> {
        let lines: Vec<String> = (&mut self.1).lines().map(Result::unwrap).collect();
        assert!(self.0.wait().unwrap().success(), "listener failed after {lines:?}");
        lines
    }
}

fn engine() -> Arc<Engine> {
    Engine::start(EngineOptions {
        config_dir: None,
        backends: vec![Box::new(WinMmBackend::new()), Box::new(TeVirtualMidi::new())],
        power_events: true,
        on_change: None,
        port_verifier: Some(Box::new(|| {
            Ok(probe(&["list"]).lines().filter_map(|l| l.split_once('\t')).map(|l| l.1.to_string()).collect())
        })),
    })
    .unwrap()
}

#[test]
#[ignore = "requires the teVirtualMIDI driver"]
fn separate_process_sees_ports_and_receives_routed_midi() {
    assert!(TeVirtualMidi::new().available(), "driver not installed");
    let tag = std::process::id() % 100_000;
    let names: Vec<String> = ["Src", "A", "B"].iter().map(|n| format!("MHTest {tag} {n}")).collect();
    let engine = engine();
    let ids: Vec<String> =
        names.iter().map(|n| engine.create_port(PortDef { name: n.clone(), ..Default::default() }).unwrap()).collect();

    // Gate A: another process enumerates the ports in both directions.
    let listing = probe(&["list"]);
    for n in &names {
        assert!(listing.contains(&format!("input\t{n}")) && listing.contains(&format!("output\t{n}")), "{listing}");
    }

    let s = engine.snapshot().unwrap();
    let end = |i: usize, d: Direction| {
        let suffix = if d == Direction::Source { "in" } else { "out" };
        let id = format!("virtual:{}:{suffix}", ids[i]);
        s.endpoints.iter().find(|e| e.endpoint.id == id).unwrap().endpoint.to_ref()
    };
    // Our own ports must not also appear as ordinary system devices.
    assert!(!s.endpoints.iter().any(|e| e.endpoint.backend == "winmm" && names.contains(&e.endpoint.name)));

    for target in [1usize, 2] {
        let mut r = Route::new(&names[target], end(0, Direction::Source), end(target, Direction::Destination));
        r.id = String::new();
        if target == 2 {
            r.mappings = vec![MappingRule::simple(Action::Transpose { semitones: 12 })];
        }
        engine.save_route(r).unwrap();
    }
    assert!(engine.snapshot().unwrap().routes.iter().all(|r| r.state == RouteState::Active));

    // Gate B: Note On/Off, CC, Program Change, Pitch Bend, clock and SysEx.
    let messages = ["90 3C 64", "80 3C 40", "B0 40 7F", "C0 05", "E0 00 40", "F8", "F0 7E 7F 09 01 F7"];
    let a = Listener::start(&names[1], messages.len());
    let b = Listener::start(&names[2], messages.len());
    let mut args = vec!["send", names[0].as_str()];
    args.extend(messages);
    probe(&args);
    let got_a = a.finish();
    let got_b = b.finish();
    println!("A received: {got_a:?}\nB received: {got_b:?}");
    assert_eq!(got_a, messages);
    let mut transposed = messages.to_vec();
    transposed[0] = "90 48 64";
    transposed[1] = "80 48 40";
    assert_eq!(got_b, transposed);

    let s = engine.snapshot().unwrap();
    println!("latency inside engine: {:?}", s.latency);
    assert_eq!(s.counters.messages_sent_total, 14);
    assert_eq!(s.counters.messages_send_failed_total, 0);

    // Gate E: exit withdraws the ports.
    engine.shutdown();
    let after = probe(&["list"]);
    assert!(names.iter().all(|n| !after.contains(n.as_str())), "ports remain: {after}");
}

#[test]
#[ignore = "requires the teVirtualMIDI driver"]
fn repeated_open_close_and_sustained_traffic() {
    let tag = std::process::id() % 100_000;
    let (src, dst) = (format!("MHLoad {tag} in"), format!("MHLoad {tag} out"));
    let engine = engine();
    let a = engine.create_port(PortDef { name: src.clone(), ..Default::default() }).unwrap();
    let b = engine.create_port(PortDef { name: dst.clone(), ..Default::default() }).unwrap();
    let r = |id: &str, n: &str| midi_hub_engine::core::EndpointRef { id: id.into(), name: n.into() };
    let route = Route::new("load", r(&format!("virtual:{a}:in"), &src), r(&format!("virtual:{b}:out"), &dst));
    let id = engine.save_route(route).unwrap().id;
    for _ in 0..25 {
        engine.set_route_enabled(&id, false, false).unwrap();
        engine.set_route_enabled(&id, true, false).unwrap();
    }
    let listener = Listener::start(&dst, 1000);
    let mut args = vec!["send".to_string(), src.clone()];
    args.extend((0..1000).map(|i| format!("B0 01 {:02X}", i % 128)));
    probe(&args.iter().map(String::as_str).collect::<Vec<_>>());
    let got = listener.finish();
    assert_eq!(got, args[2..].to_vec());
    let s = engine.snapshot().unwrap();
    println!("1000 messages, latency: {:?}", s.latency);
    assert_eq!(s.counters.messages_queue_overflow_total, 0);
    engine.delete_port(&a, true).unwrap();
    engine.delete_port(&b, true).unwrap();
}
