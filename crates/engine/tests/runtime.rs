//! Engine behaviour against the in-memory backend. This proves routing logic,
//! not that Windows or another application can see anything.
use midi_hub_engine::backend::fake::FakeBackend;
use midi_hub_engine::config::PortDef;
use midi_hub_engine::core::{Endpoint, EndpointRef, ErrorCode};
use midi_hub_engine::engine::mapping::{Action, MappingRule};
use midi_hub_engine::engine::route::Route;
use midi_hub_engine::engine::runtime::{Engine, EngineOptions, EngineState, RouteState, Snapshot};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn start(fake: &FakeBackend, dir: Option<PathBuf>) -> Arc<Engine> {
    Engine::start(EngineOptions {
        config_dir: dir,
        backends: vec![Box::new(fake.clone())],
        power_events: false,
        port_verifier: None,
        on_change: None,
    })
    .unwrap()
}

#[track_caller]
fn wait(what: &str, mut ready: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ready() {
        assert!(start.elapsed() < Duration::from_secs(30), "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("midihub-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn route(name: &str, from: &Endpoint, to: &Endpoint) -> Route {
    let mut r = Route::new(name, from.to_ref(), to.to_ref());
    r.id = String::new();
    r
}

fn state_of(s: &Snapshot, id: &str) -> RouteState {
    s.routes.iter().find(|r| r.id == id).unwrap().state
}

/// A receiver that stops keeping up must not make Panic block the router, nor
/// make Panic wait behind its backlog.
#[test]
fn a_congested_output_never_stalls_panic_or_other_routes() {
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let fast = fake.add_output("Fast");
    let slow = fake.add_output("Slow");
    fake.set_send_delay(&slow.id, Duration::from_millis(40));
    let engine = start(&fake, None);
    let mut settings = engine.snapshot().unwrap().config.settings;
    settings.rate_limit_per_sec = 100_000;
    engine.save_settings(settings).unwrap();
    engine.save_route(route("fast", &key, &fast)).unwrap();
    engine.save_route(route("slow", &key, &slow)).unwrap();
    for i in 0..3000u32 {
        assert!(fake.inject(&key.id, &[0x90, (i % 100) as u8, 100]));
    }
    wait("the fast output has everything", || fake.sent(&fast.id).len() == 3000);

    let started = Instant::now();
    engine.panic(None).unwrap();
    let call = started.elapsed();
    assert!(call < Duration::from_millis(500), "panic blocked the engine for {call:?}");

    let next = Instant::now();
    fake.inject(&key.id, &[0x90, 1, 1]);
    wait("the other route still flows", || fake.sent(&fast.id).last() == Some(&vec![0x90, 1, 1]));
    let flow = next.elapsed();
    assert!(flow < Duration::from_millis(500), "the fast route waited {flow:?}");

    // The stuck output gets its releases and panic messages without first
    // playing the two thousand notes that were still queued for it.
    wait("panic reaches the slow output", || fake.sent(&slow.id).contains(&vec![0xBF, 120, 0]));
    let old = fake.sent(&slow.id).iter().filter(|m| m[0] == 0x90 && m[2] == 100).count();
    assert!(old < 300, "{old} queued notes were still played after Panic");
    assert!(started.elapsed() < Duration::from_secs(20), "panic took {:?}", started.elapsed());
}

/// The diagnostics must say where time goes and which output is the slow one.
#[test]
fn timings_name_the_stage_and_the_congested_output() {
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let fast = fake.add_output("Fast");
    let slow = fake.add_output("Slow");
    fake.set_send_delay(&slow.id, Duration::from_millis(20));
    let engine = start(&fake, None);
    engine.save_route(route("fast", &key, &fast)).unwrap();
    engine.save_route(route("slow", &key, &slow)).unwrap();
    for n in 0..40u8 {
        fake.inject(&key.id, &[0x90, n, 100]);
    }
    wait("delivered", || fake.sent(&slow.id).len() == 40 && fake.sent(&fast.id).len() == 40);
    wait("recorded", || engine.snapshot().unwrap().outputs.iter().map(|o| o.sends).sum::<u64>() == 80);

    let s = engine.snapshot().unwrap();
    assert_eq!((s.stages.ingress_wait.samples, s.stages.processing.samples), (40, 40));
    assert!(s.stages.guard.samples >= 1 && s.stages.filter_and_mapping.samples >= 1);
    assert_eq!((s.latency.samples, s.route_latency.len()), (80, 2));
    let of = |id: &str| s.outputs.iter().find(|o| o.endpoint == id).unwrap();
    assert!(of(&slow.id).send.median_us >= 15_000, "{:?}", of(&slow.id));
    assert_eq!(of(&slow.id).slow_sends, 40);
    assert!(of(&fast.id).send.median_us < 5_000, "{:?}", of(&fast.id));
    // 40 messages queued behind a 20 ms driver: the last waited most of 0.8 s.
    assert!(of(&slow.id).wait.max_us >= 400_000 && of(&slow.id).queue_high_water >= 20, "{:?}", of(&slow.id));
    assert!(of(&fast.id).wait.max_us < of(&slow.id).wait.max_us);
    assert_eq!(of(&slow.id).name, "Slow");
}

#[test]
fn fan_out_keeps_order_applies_per_route_mapping_and_releases_on_stop() {
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let outs: Vec<_> = ["Logger", "Lab", "Bridge"].iter().map(|n| fake.add_output(n)).collect();
    let engine = start(&fake, None);
    let mut ids = vec![];
    for (i, o) in outs.iter().enumerate() {
        let mut r = route(&o.name, &key, o);
        if i == 1 {
            r.mappings = vec![MappingRule::simple(Action::Transpose { semitones: 12 })];
        }
        ids.push(engine.save_route(r).unwrap().id);
    }
    for n in 0..100u8 {
        assert!(fake.inject(&key.id, &[0x90, n, 100]));
    }
    wait("fan-out", || outs.iter().all(|o| fake.sent(&o.id).len() == 100));
    assert_eq!(fake.sent(&outs[0].id), (0..100u8).map(|n| vec![0x90, n, 100]).collect::<Vec<_>>());
    assert_eq!(fake.sent(&outs[1].id)[0], vec![0x90, 12, 100]);
    let s = engine.snapshot().unwrap();
    assert_eq!(s.state, EngineState::Ready);
    assert_eq!(s.counters.messages_sent_total, 300);
    assert_eq!(s.active_notes, 300);
    assert!(s.latency.samples == 300);

    // Disabling one route releases only its notes, on the transposed pitches.
    fake.clear_sent();
    engine.set_route_enabled(&ids[1], false, false).unwrap();
    wait("note offs", || fake.sent(&outs[1].id).len() == 100);
    assert_eq!(fake.sent(&outs[1].id)[0], vec![0x80, 12, 0]);
    assert!(fake.sent(&outs[0].id).is_empty());
    assert!(!fake.is_output_open(&outs[1].id));

    // Exit releases the rest and closes every session.
    engine.shutdown();
    assert_eq!(fake.sent(&outs[0].id).len(), 100);
    assert!(!fake.is_input_open(&key.id) && !fake.is_output_open(&outs[0].id));
    assert_eq!(engine.snapshot().unwrap_err().code, ErrorCode::IpcUnavailable);
}

#[test]
fn merge_preserves_per_source_order() {
    let fake = FakeBackend::new();
    let a = fake.add_input("A");
    let b = fake.add_input("B");
    let out = fake.add_output("Out");
    let engine = start(&fake, None);
    engine.save_route(route("a", &a, &out)).unwrap();
    engine.save_route(route("b", &b, &out)).unwrap();
    for n in 0..100u8 {
        fake.inject(&a.id, &[0xB0, 1, n]);
        fake.inject(&b.id, &[0xB1, 1, n]);
    }
    wait("merge", || fake.sent(&out.id).len() == 200);
    for status in [0xB0u8, 0xB1] {
        let values: Vec<u8> = fake.sent(&out.id).iter().filter(|m| m[0] == status).map(|m| m[2]).collect();
        assert_eq!(values, (0..100).collect::<Vec<u8>>());
    }
}

#[test]
fn slow_or_failing_destination_does_not_stall_others() {
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let slow = fake.add_output("Slow");
    let bad = fake.add_output("Bad");
    let good = fake.add_output("Good");
    fake.set_send_delay(&slow.id, Duration::from_millis(100));
    fake.set_fail_send(&bad.id, true);
    let engine = start(&fake, None);
    engine.save_route(route("slow", &key, &slow)).unwrap();
    let bad_id = engine.save_route(route("bad", &key, &bad)).unwrap().id;
    engine.save_route(route("good", &key, &good)).unwrap();
    let begin = Instant::now();
    for n in 0..40u8 {
        fake.inject(&key.id, &[0xB0, 1, n]);
    }
    wait("good output", || fake.sent(&good.id).len() == 40);
    assert!(begin.elapsed() < Duration::from_millis(3900));
    assert!(fake.sent(&slow.id).len() < 40);
    wait("failures", || engine.snapshot().unwrap().counters.messages_send_failed_total == 40);
    let s = engine.snapshot().unwrap();
    assert_eq!(state_of(&s, &bad_id), RouteState::Degraded);
    assert_eq!(s.state, EngineState::Degraded);
    let e = s.errors.iter().find(|e| e.error.code == ErrorCode::OutputSendFailed).unwrap();
    assert_eq!(e.count, 40, "identical errors are grouped");
}

#[test]
fn delay_is_applied_and_cancelled_with_the_route() {
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let out = fake.add_output("Out");
    let engine = start(&fake, None);
    let mut r = route("delayed", &key, &out);
    r.delay_ms = 1500;
    let id = engine.save_route(r).unwrap().id;
    let begin = Instant::now();
    fake.inject(&key.id, &[0xB0, 1, 1]);
    wait("delayed send", || fake.sent(&out.id).len() == 1);
    assert!(begin.elapsed() >= Duration::from_millis(1495));
    fake.clear_sent();
    fake.inject(&key.id, &[0x90, 60, 1]);
    engine.set_route_muted(&id, true).unwrap();
    std::thread::sleep(Duration::from_millis(2000));
    // The pending Note On was cancelled; only its release may appear.
    assert!(fake.sent(&out.id).iter().all(|m| m[0] == 0x80));
}

#[test]
fn flood_trips_only_the_offending_route_and_can_be_reset() {
    let fake = FakeBackend::new();
    let noisy = fake.add_input("Noisy");
    let calm = fake.add_input("Calm");
    let a = fake.add_output("A");
    let b = fake.add_output("B");
    let engine = start(&fake, None);
    let mut settings = engine.snapshot().unwrap().config.settings;
    settings.rate_limit_per_sec = 100;
    engine.save_settings(settings).unwrap();
    let bad = engine.save_route(route("noisy", &noisy, &a)).unwrap().id;
    let ok = engine.save_route(route("calm", &calm, &b)).unwrap().id;
    for _ in 0..500 {
        fake.inject(&noisy.id, &[0xF8]);
    }
    fake.inject(&calm.id, &[0xF8]);
    wait("calm", || fake.sent(&b.id).len() == 1);
    let s = engine.snapshot().unwrap();
    assert_eq!(state_of(&s, &bad), RouteState::Tripped);
    assert_eq!(state_of(&s, &ok), RouteState::Active);
    assert_eq!(s.counters.feedback_breaker_trips_total, 1);
    assert!(fake.sent(&a.id).len() <= 100);
    engine.reset_breaker(&bad).unwrap();
    assert_eq!(state_of(&engine.snapshot().unwrap(), &bad), RouteState::Active);
}

#[test]
fn loops_need_acknowledgement_and_internal_loops_hit_the_hop_limit() {
    let fake = FakeBackend::new();
    let in_a = fake.add_input("Loop");
    let out_a = fake.add_output("Loop");
    let engine = start(&fake, None);
    let looped = route("self", &in_a, &out_a);
    let err = engine.save_route(looped.clone()).unwrap_err();
    assert_eq!(err.code, ErrorCode::RouteCycleWarning);
    assert!(engine.snapshot().unwrap().routes.is_empty());
    let mut acknowledged = looped;
    acknowledged.allow_cycle = true;
    engine.save_route(acknowledged).unwrap();

    // key -> bus:x -> bus:y -> bus:x : the engine's own loop.
    let key = fake.add_input("Keys");
    engine.refresh().unwrap();
    let bus = |n: &str| EndpointRef { id: format!("bus:{n}"), name: format!("bus {n}") };
    let mut ids = vec![];
    for (name, from, to) in [("in", key.to_ref(), bus("x")), ("xy", bus("x"), bus("y")), ("yx", bus("y"), bus("x"))] {
        let mut r = Route::new(name, from, to);
        r.allow_cycle = true;
        ids.push(engine.save_route(r).unwrap().id);
    }
    fake.inject(&key.id, &[0x90, 1, 1]);
    wait("breaker", || engine.snapshot().unwrap().counters.feedback_breaker_trips_total >= 1);
    let s = engine.snapshot().unwrap();
    assert!(ids[1..].iter().any(|i| state_of(&s, i) == RouteState::Tripped));
    assert_eq!(state_of(&s, &ids[0]), RouteState::Active);
}

#[test]
fn removal_reconnect_and_no_rebinding_by_name() {
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let out = fake.add_output("Out");
    let other_in = fake.add_input("Pad");
    let other_out = fake.add_output("Pad out");
    let engine = start(&fake, None);
    let a = engine.save_route(route("main", &key, &out)).unwrap().id;
    let b = engine.save_route(route("pad", &other_in, &other_out)).unwrap().id;
    fake.inject(&key.id, &[0x90, 60, 100]);
    wait("note", || fake.sent(&out.id).len() == 1);

    // Input unplugged while a note sounds: it is released.
    fake.remove(&key.id);
    wait("release", || fake.sent(&out.id).len() == 2);
    assert_eq!(fake.sent(&out.id)[1], vec![0x80, 60, 0]);
    let s = engine.snapshot().unwrap();
    assert_eq!(state_of(&s, &a), RouteState::Unresolved);
    assert_eq!(state_of(&s, &b), RouteState::Active);

    // A different device with the same name is offered, never bound.
    let imposter = Endpoint { id: "fake:in:other".into(), ..key.clone() };
    fake.add_input("other");
    engine.refresh().unwrap();
    assert_eq!(state_of(&engine.snapshot().unwrap(), &a), RouteState::Unresolved);
    assert!(!fake.is_input_open(&imposter.id));

    fake.add_input("Keys");
    wait("reconnect", || state_of(&engine.snapshot().unwrap(), &a) == RouteState::Active);
    fake.inject(&key.id, &[0x90, 61, 100]);
    wait("flow", || fake.sent(&out.id).len() == 3);
    assert!(engine.snapshot().unwrap().counters.route_reconnect_attempts_total >= 1);
}

#[test]
fn busy_device_is_reported_and_other_routes_continue() {
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let busy = fake.add_output("Busy");
    let free = fake.add_output("Free");
    fake.set_fail_open(&busy.id, true);
    let engine = start(&fake, None);
    let a = engine.save_route(route("busy", &key, &busy)).unwrap().id;
    let b = engine.save_route(route("free", &key, &free)).unwrap().id;
    let s = engine.snapshot().unwrap();
    assert_eq!(state_of(&s, &a), RouteState::Unavailable);
    assert_eq!(state_of(&s, &b), RouteState::Active);
    fake.inject(&key.id, &[0xF8]);
    wait("free", || fake.sent(&free.id).len() == 1);
}

#[test]
fn pause_panic_and_suspend_resume() {
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let out = fake.add_output("Out");
    let engine = start(&fake, None);
    let id = engine.save_route(route("r", &key, &out)).unwrap().id;
    fake.inject(&key.id, &[0x90, 60, 100]);
    wait("note", || fake.sent(&out.id).len() == 1);
    fake.clear_sent();
    engine.panic(None).unwrap();
    wait("panic", || fake.sent(&out.id).len() == 49);
    assert_eq!(fake.sent(&out.id)[0], vec![0x80, 60, 0]);
    assert!(fake.sent(&out.id).iter().all(|m| m[0] != 0xFF));

    engine.set_paused(true).unwrap();
    assert_eq!(state_of(&engine.snapshot().unwrap(), &id), RouteState::Paused);
    assert!(!fake.is_input_open(&key.id));
    engine.set_paused(false).unwrap();
    assert!(fake.is_input_open(&key.id));

    engine.set_suspended(true).unwrap();
    wait("suspend closes", || !fake.is_input_open(&key.id) && !fake.is_output_open(&out.id));
    engine.set_suspended(false).unwrap();
    wait("resume", || fake.is_input_open(&key.id) && fake.is_output_open(&out.id));
}

/// Seen on real hardware: a USB keyboard cannot be opened for a while after the
/// PC wakes, and no device change announces that it is ready again.
#[test]
fn a_device_not_ready_after_resume_is_retried() {
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let out = fake.add_output("Out");
    let engine = start(&fake, None);
    let id = engine.save_route(route("r", &key, &out)).unwrap().id;

    engine.set_suspended(true).unwrap();
    wait("suspend closes", || !fake.is_input_open(&key.id));
    fake.set_fail_open(&key.id, true);
    engine.set_suspended(false).unwrap();
    wait("reported", || state_of(&engine.snapshot().unwrap(), &id) == RouteState::Unavailable);
    std::thread::sleep(std::time::Duration::from_secs(9));
    fake.set_fail_open(&key.id, false);

    let until = std::time::Instant::now() + std::time::Duration::from_secs(25);
    while state_of(&engine.snapshot().unwrap(), &id) != RouteState::Active {
        assert!(std::time::Instant::now() < until, "the route never recovered by itself");
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    fake.inject(&key.id, &[0x90, 60, 100]);
    wait("flow", || fake.sent(&out.id).len() == 1);
}

#[test]
fn note_activity_follows_the_keyboard() {
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let out = fake.add_output("Out");
    let engine = start(&fake, None);
    engine.save_route(route("r", &key, &out)).unwrap();
    let held = || engine.note_activity().first().map(|a| a.held.clone()).unwrap_or_default();

    fake.inject(&key.id, &[0x90, 60, 100]);
    wait("held", || held() == vec![60]);
    let a = engine.note_activity().remove(0);
    assert_eq!((a.source.as_str(), a.last_note, a.velocity, a.count), (key.id.as_str(), Some(60), 100, 1));

    // A tap shorter than the interface's polling gap is still reported.
    fake.inject(&key.id, &[0x90, 60, 0]);
    wait("released", || held().is_empty());
    assert_eq!(engine.note_activity()[0].struck, vec![60]);
    std::thread::sleep(Duration::from_millis(400));
    assert!(engine.note_activity()[0].struck.is_empty());

    fake.inject(&key.id, &[0x90, 62, 90]);
    wait("held again", || held() == vec![62]);
    engine.panic(None).unwrap();
    assert!(held().is_empty());

    fake.inject(&key.id, &[0x90, 64, 90]);
    wait("held before unplug", || held() == vec![64]);
    fake.remove(&key.id);
    wait("gone", || engine.note_activity().is_empty());
}

#[test]
fn pc_sound_mutes_only_routes_into_the_windows_synth() {
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let synth = fake.add_output("Microsoft GS Wavetable Synth");
    let other = fake.add_output("App port");
    let engine = start(&fake, None);
    assert_eq!(engine.set_pc_sound(false).unwrap(), 0);
    let a = engine.save_route(route("synth", &key, &synth)).unwrap().id;
    let b = engine.save_route(route("app", &key, &other)).unwrap().id;

    assert_eq!(engine.set_pc_sound(false).unwrap(), 1);
    let s = engine.snapshot().unwrap();
    assert_eq!((state_of(&s, &a), state_of(&s, &b)), (RouteState::Muted, RouteState::Active));
    fake.inject(&key.id, &[0x90, 60, 100]);
    wait("app only", || fake.sent(&other.id).len() == 1);
    assert!(fake.sent(&synth.id).is_empty());

    assert_eq!(engine.set_pc_sound(true).unwrap(), 1);
    assert_eq!(state_of(&engine.snapshot().unwrap(), &a), RouteState::Active);
}

#[test]
fn pc_sound_is_remembered_safe_when_the_synth_is_missing_and_leaves_the_rest_alone() {
    let dir = temp("pcsound");
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let synth = fake.add_output("Microsoft GS Wavetable Synth");
    let apps: Vec<_> = ["Piano Logger", "Music Lab", "Chrome", "Roblox"].iter().map(|n| fake.add_output(n)).collect();
    let engine = start(&fake, Some(dir.clone()));
    let id = engine.save_route(route("synth", &key, &synth)).unwrap().id;
    let others: Vec<String> = apps.iter().map(|a| engine.save_route(route(&a.name, &key, a)).unwrap().id).collect();
    let default = engine.snapshot().unwrap().config.active_profile_id;
    let spare = engine.create_profile("Spare", true).unwrap();
    let muted_in = |s: &Snapshot, profile: &str| {
        let p = s.config.profiles.iter().find(|p| p.id == profile).unwrap();
        p.routes.iter().filter(|r| r.muted).map(|r| r.destination.name.clone()).collect::<Vec<_>>()
    };

    // A held note is released on the synth only.
    fake.inject(&key.id, &[0x90, 60, 100]);
    wait("note", || fake.sent(&synth.id).len() == 1 && apps.iter().all(|a| fake.sent(&a.id).len() == 1));
    assert_eq!(engine.set_pc_sound(false).unwrap(), 1);
    wait("released", || fake.sent(&synth.id).last() == Some(&vec![0x80, 60, 0]));
    assert!(apps.iter().all(|a| fake.sent(&a.id).len() == 1), "an app route was touched");
    let s = engine.snapshot().unwrap();
    assert!(others.iter().all(|r| state_of(&s, r) == RouteState::Active));
    assert_eq!(muted_in(&s, &default), ["Microsoft GS Wavetable Synth"]);
    assert!(muted_in(&s, &spare).is_empty(), "another profile was changed");

    // Remembered across a restart.
    engine.shutdown();
    let engine = start(&fake, Some(dir.clone()));
    assert_eq!(state_of(&engine.snapshot().unwrap(), &id), RouteState::Muted);

    // Works while the synth is absent, and applies when it returns.
    fake.remove(&synth.id);
    wait("absent", || state_of(&engine.snapshot().unwrap(), &id) == RouteState::Unresolved);
    assert_eq!(engine.set_pc_sound(true).unwrap(), 1);
    fake.add_output("Microsoft GS Wavetable Synth");
    wait("back", || state_of(&engine.snapshot().unwrap(), &id) == RouteState::Active);

    // Switching sound on also enables the synth route if every one is disabled.
    engine.set_route_enabled(&id, false, false).unwrap();
    engine.set_pc_sound(true).unwrap();
    assert_eq!(state_of(&engine.snapshot().unwrap(), &id), RouteState::Active);
    let _ = std::fs::remove_dir_all(dir);
}

/// A rule limited by velocity only ever matches the Note On. The Note Off must
/// still follow its note, or the changed note sounds for ever.
#[test]
fn note_off_follows_its_note_on_through_velocity_limited_mappings() {
    use midi_hub_engine::engine::filter::{Criteria, Range};
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let out = fake.add_output("Out");
    let engine = start(&fake, None);
    let loud = |action| {
        let mut rule = MappingRule::simple(action);
        rule.conditions = Criteria { velocity: Some(Range { min: 80, max: 127 }), ..Default::default() };
        rule
    };
    let mut r = route("loud", &key, &out);
    r.mappings = vec![loud(Action::Transpose { semitones: 12 }), loud(Action::SetChannel { channel: 3 })];
    let id = engine.save_route(r).unwrap().id;
    let expect = |bytes: &[&[u8]]| {
        wait("output", || fake.sent(&out.id).len() >= bytes.len());
        assert_eq!(fake.sent(&out.id), bytes.iter().map(|b| b.to_vec()).collect::<Vec<_>>());
        fake.clear_sent();
    };

    // Loud: changed. Its release (as velocity-zero Note On) must match.
    fake.inject(&key.id, &[0x90, 60, 100]);
    fake.inject(&key.id, &[0x90, 60, 0]);
    expect(&[&[0x92, 72, 100], &[0x82, 72, 0]]);
    // Soft: unchanged, release unchanged, release velocity kept.
    fake.inject(&key.id, &[0x90, 62, 30]);
    fake.inject(&key.id, &[0x80, 62, 44]);
    expect(&[&[0x90, 62, 30], &[0x80, 62, 44]]);
    // The same key struck soft then loud while held: both are released.
    fake.inject(&key.id, &[0x90, 64, 30]);
    fake.inject(&key.id, &[0x90, 64, 110]);
    fake.inject(&key.id, &[0x80, 64, 0]);
    expect(&[&[0x90, 64, 30], &[0x92, 76, 110], &[0x80, 64, 0], &[0x82, 76, 0]]);
    // A release with no remembered note passes through as before.
    fake.inject(&key.id, &[0x80, 70, 0]);
    expect(&[&[0x80, 70, 0]]);
    // Nothing is left to release after a stop.
    fake.inject(&key.id, &[0x90, 65, 100]);
    engine.set_route_muted(&id, true).unwrap();
    expect(&[&[0x92, 77, 100], &[0x82, 77, 0]]);
}

#[test]
fn every_message_type_is_routed_byte_for_byte() {
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let out = fake.add_output("Out");
    let engine = start(&fake, None);
    engine.save_route(route("all", &key, &out)).unwrap();
    let mut all: Vec<Vec<u8>> = vec![];
    for c in [0u8, 15] {
        for status in [0x80u8, 0x90, 0xA0, 0xB0, 0xE0] {
            all.extend([vec![status | c, 0, 0], vec![status | c, 127, 127]]);
        }
        for status in [0xC0u8, 0xD0] {
            all.extend([vec![status | c, 0], vec![status | c, 127]]);
        }
    }
    all.extend([vec![0xF1, 0x7F], vec![0xF2, 0x01, 0x02], vec![0xF3, 5], vec![0xF6]]);
    all.extend([0xF8u8, 0xFA, 0xFB, 0xFC, 0xFE, 0xFF].map(|b| vec![b]));
    let mut sysex = vec![0xF0];
    sysex.extend((0..4000u32).map(|i| (i % 128) as u8));
    sysex.push(0xF7);
    all.extend([vec![0xF0, 0xF7], sysex]);
    for m in &all {
        assert!(fake.inject(&key.id, m), "{m:02X?} was not accepted");
    }
    wait("all", || fake.sent(&out.id).len() == all.len());
    assert_eq!(fake.sent(&out.id), all);
}

#[test]
fn one_routes_mapping_never_changes_another_routes_messages() {
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let a = fake.add_output("A");
    let b = fake.add_output("B");
    let engine = start(&fake, None);
    let mut up = route("up", &key, &a);
    up.mappings =
        vec![MappingRule::simple(Action::Transpose { semitones: 127 }), MappingRule::simple(Action::SetChannel { channel: 16 })];
    engine.save_route(up).unwrap();
    engine.save_route(route("plain", &key, &b)).unwrap();
    for m in [[0x90, 127, 1], [0x80, 127, 0], [0x90, 0, 127], [0x80, 0, 64]] {
        fake.inject(&key.id, &m);
    }
    wait("both", || fake.sent(&a.id).len() == 4 && fake.sent(&b.id).len() == 4);
    assert_eq!(fake.sent(&a.id), [[0x9F, 127, 1], [0x8F, 127, 0], [0x9F, 127, 127], [0x8F, 127, 64]]);
    assert_eq!(fake.sent(&b.id), [[0x90, 127, 1], [0x80, 127, 0], [0x90, 0, 127], [0x80, 0, 64]]);
}

#[test]
fn panic_works_while_a_breaker_is_tripped_and_routing_recovers() {
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let out = fake.add_output("Out");
    let engine = start(&fake, None);
    let mut settings = engine.snapshot().unwrap().config.settings;
    settings.rate_limit_per_sec = 100;
    engine.save_settings(settings).unwrap();
    let id = engine.save_route(route("r", &key, &out)).unwrap().id;
    for i in 0..400u32 {
        fake.inject(&key.id, &[0xB0, (i % 100) as u8, (i % 128) as u8]);
    }
    wait("tripped", || state_of(&engine.snapshot().unwrap(), &id) == RouteState::Tripped);
    fake.clear_sent();
    engine.panic(None).unwrap();
    wait("panic", || fake.sent(&out.id).contains(&vec![0xBF, 120, 0]));
    assert_eq!(state_of(&engine.snapshot().unwrap(), &id), RouteState::Tripped, "panic does not re-arm a route");
    engine.reset_breaker(&id).unwrap();
    std::thread::sleep(Duration::from_millis(1100));
    fake.clear_sent();
    fake.inject(&key.id, &[0x90, 60, 100]);
    wait("flows again", || fake.sent(&out.id) == [[0x90, 60, 100]]);
}

#[test]
fn hostile_or_oversized_imports_are_rejected_or_arrive_disabled() {
    let dir = temp("hostile");
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let out = fake.add_output("Out");
    let engine = start(&fake, None);
    engine.save_route(route("r", &key, &out)).unwrap();
    let active = engine.snapshot().unwrap().config.active_profile_id;
    let path = dir.join("p.json");
    engine.export_profile(&active, &path).unwrap();
    let good: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let write = |v: &Value| std::fs::write(&path, v.to_string()).unwrap();

    // Too many routes, and nesting deep enough to exhaust a naive parser.
    let mut many = good.clone();
    let one = many["profile"]["routes"][0].clone();
    many["profile"]["routes"] = Value::Array(
        (0..513)
            .map(|i| {
                let mut r = one.clone();
                r["id"] = format!("route-{i}").into();
                r
            })
            .collect(),
    );
    write(&many);
    assert_eq!(engine.preview_import(&path).unwrap_err().code, ErrorCode::ProfileImportRejected);
    std::fs::write(&path, format!("{}{}", "[".repeat(200_000), "]".repeat(200_000))).unwrap();
    assert_eq!(engine.preview_import(&path).unwrap_err().code, ErrorCode::ProfileImportRejected);

    // Unknown fields do nothing; missing devices and loops arrive switched off.
    let mut odd = good.clone();
    odd["profile"]["runOnImport"] = "cmd /c calc".into();
    let routes = odd["profile"]["routes"].as_array_mut().unwrap();
    let mut there = routes[0].clone();
    there["id"] = "route-loop-a".into();
    there["source"] = serde_json::json!({"id":"bus:x","name":"x"});
    there["destination"] = serde_json::json!({"id":"bus:y","name":"y"});
    there["allowCycle"] = true.into();
    let mut back = there.clone();
    back["id"] = "route-loop-b".into();
    back["source"] = there["destination"].clone();
    back["destination"] = there["source"].clone();
    routes[0]["source"] = serde_json::json!({"id":"winmm:in:ffff","name":"Gone"});
    routes.extend([there, back]);
    write(&odd);
    let preview = engine.preview_import(&path).unwrap();
    assert!(preview.unresolved.contains(&"Gone".to_string()), "{:?}", preview.unresolved);
    let id = engine.apply_import(&path).unwrap();
    let c = engine.snapshot().unwrap().config;
    let imported = c.profiles.iter().find(|p| p.id == id).unwrap();
    assert!(imported.routes.iter().all(|r| !r.allow_cycle));
    // The two routes forming a loop are switched off; adding a profile never activates it.
    assert_eq!(imported.routes.iter().filter(|r| r.source.id.starts_with("bus:") && !r.enabled).count(), 2);
    assert_eq!(c.active_profile_id, active);
    // Unknown fields are kept for newer versions, as data: nothing reads them.
    assert_eq!(imported.extra.get("runOnImport"), Some(&Value::from("cmd /c calc")));
    let _ = std::fs::remove_dir_all(dir);
}

/// Waits until the output has exactly this much, then checks it byte for byte.
#[track_caller]
fn expect_sent(fake: &FakeBackend, id: &str, bytes: &[[u8; 3]]) {
    wait("output", || fake.sent(id).len() >= bytes.len());
    std::thread::sleep(Duration::from_millis(40));
    assert_eq!(fake.sent(id), bytes.iter().map(|b| b.to_vec()).collect::<Vec<_>>());
    fake.clear_sent();
}

/// Two keys sent to one note: releasing either must not silence the other, and
/// the note ends when the last key is released.
#[test]
fn keys_that_map_to_one_note_share_it_until_the_last_release() {
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let out = fake.add_output("Out");
    let engine = start(&fake, None);
    let mut r = route("clamp", &key, &out);
    r.mappings = vec![MappingRule::simple(Action::Transpose { semitones: 12 })];
    engine.save_route(r).unwrap();
    for (first, second) in [(120u8, 125u8), (125, 120)] {
        fake.inject(&key.id, &[0x90, 120, 100]);
        fake.inject(&key.id, &[0x90, 125, 90]);
        expect_sent(&fake, &out.id, &[[0x90, 127, 100], [0x90, 127, 90]]);
        fake.inject(&key.id, &[0x80, first, 0]);
        expect_sent(&fake, &out.id, &[]);
        assert_eq!(engine.snapshot().unwrap().active_notes, 1);
        // One release per key that joined, so no voice is left sounding.
        fake.inject(&key.id, &[0x80, second, 7]);
        expect_sent(&fake, &out.id, &[[0x80, 127, 7], [0x80, 127, 7]]);
        assert_eq!(engine.snapshot().unwrap().active_notes, 0);
    }
    // A single key struck twice still needs, and gets, a single release.
    fake.inject(&key.id, &[0x90, 60, 100]);
    fake.inject(&key.id, &[0x90, 60, 101]);
    fake.inject(&key.id, &[0x90, 60, 0]);
    expect_sent(&fake, &out.id, &[[0x90, 72, 100], [0x90, 72, 101], [0x90, 72, 0]]);
    // Channels are separate notes.
    fake.inject(&key.id, &[0x90, 120, 100]);
    fake.inject(&key.id, &[0x91, 125, 100]);
    fake.inject(&key.id, &[0x80, 120, 0]);
    expect_sent(&fake, &out.id, &[[0x90, 127, 100], [0x91, 127, 100], [0x80, 127, 0]]);
}

#[test]
fn routes_sharing_a_destination_do_not_release_each_others_notes() {
    let fake = FakeBackend::new();
    let a = fake.add_input("A");
    let b = fake.add_input("B");
    let out = fake.add_output("Out");
    let other = fake.add_output("Other");
    let engine = start(&fake, None);
    let ra = engine.save_route(route("a", &a, &out)).unwrap().id;
    let rb = engine.save_route(route("b", &b, &out)).unwrap().id;
    engine.save_route(route("a-other", &a, &other)).unwrap();
    let hold = |engine: &Engine| {
        let _ = engine;
        fake.inject(&a.id, &[0x90, 60, 100]);
        fake.inject(&b.id, &[0x90, 60, 80]);
        wait("held", || fake.sent(&out.id).len() == 2 && fake.sent(&other.id).len() == 1);
        fake.clear_sent();
    };

    // Releasing one source leaves the shared note, but ends its own elsewhere.
    hold(&engine);
    fake.inject(&a.id, &[0x80, 60, 0]);
    expect_sent(&fake, &other.id, &[[0x80, 60, 0]]);
    assert!(fake.sent(&out.id).is_empty());
    fake.inject(&b.id, &[0x80, 60, 0]);
    expect_sent(&fake, &out.id, &[[0x80, 60, 0], [0x80, 60, 0]]);

    // Stopping one route keeps the note for the other; stopping both ends it.
    hold(&engine);
    engine.set_route_enabled(&ra, false, false).unwrap();
    expect_sent(&fake, &other.id, &[]);
    assert!(fake.sent(&out.id).is_empty());
    engine.set_route_enabled(&rb, false, false).unwrap();
    expect_sent(&fake, &out.id, &[[0x80, 60, 0], [0x80, 60, 0]]);
    // Only the third route, to the other output, still holds its note.
    assert_eq!(engine.snapshot().unwrap().active_notes, 1);
    engine.set_route_enabled(&ra, true, false).unwrap();
    engine.set_route_enabled(&rb, true, false).unwrap();

    // Unplugging one source behaves the same way.
    fake.clear_sent();
    hold(&engine);
    fake.remove(&a.id);
    wait("a gone", || state_of(&engine.snapshot().unwrap(), &ra) == RouteState::Unresolved);
    assert!(fake.sent(&out.id).is_empty(), "{:?}", fake.sent(&out.id));
    fake.remove(&b.id);
    expect_sent(&fake, &out.id, &[[0x80, 60, 0], [0x80, 60, 0]]);
}

#[test]
fn panic_stop_and_mapping_changes_release_shared_notes() {
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let out = fake.add_output("Out");
    let engine = start(&fake, None);
    let mut r = route("merge", &key, &out);
    r.mappings = vec![MappingRule::simple(Action::SetChannel { channel: 1 })];
    let id = engine.save_route(r.clone()).unwrap().id;
    r.id = id.clone();
    let hold = || {
        fake.inject(&key.id, &[0x90, 60, 100]);
        fake.inject(&key.id, &[0x95, 60, 100]);
        fake.inject(&key.id, &[0xB0, 64, 127]);
        fake.inject(&key.id, &[0xB5, 64, 127]);
        wait("held", || fake.sent(&out.id).len() == 4);
        fake.clear_sent();
    };
    // The pedal is shared the same way as the note.
    hold();
    fake.inject(&key.id, &[0xB0, 64, 0]);
    expect_sent(&fake, &out.id, &[]);
    fake.inject(&key.id, &[0xB5, 64, 0]);
    expect_sent(&fake, &out.id, &[[0xB0, 64, 0], [0xB0, 64, 0]]);
    fake.inject(&key.id, &[0x80, 60, 0]);
    fake.inject(&key.id, &[0x85, 60, 0]);
    expect_sent(&fake, &out.id, &[[0x80, 60, 0], [0x80, 60, 0]]);

    // Editing the mapping releases what the old mapping started.
    hold();
    r.mappings.push(MappingRule::simple(Action::Transpose { semitones: 1 }));
    engine.save_route(r).unwrap();
    expect_sent(&fake, &out.id, &[[0x80, 60, 0], [0x80, 60, 0], [0xB0, 64, 0], [0xB0, 64, 0]]);
    fake.inject(&key.id, &[0x80, 60, 0]);
    expect_sent(&fake, &out.id, &[[0x80, 61, 0]]);

    hold();
    engine.panic(None).unwrap();
    wait("panic", || fake.sent(&out.id).contains(&vec![0xBF, 120, 0]));
    assert_eq!(fake.sent(&out.id)[..2], [vec![0x80, 61, 0], vec![0x80, 61, 0]]);
    assert_eq!(engine.snapshot().unwrap().active_notes, 0);
}

/// A rule limited to one message type would change a Note On and not its Note
/// Off, exactly like a velocity limit.
#[test]
fn note_off_follows_its_note_on_through_type_limited_mappings() {
    use midi_hub_engine::core::MessageClass;
    use midi_hub_engine::engine::filter::Criteria;
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let out = fake.add_output("Out");
    let engine = start(&fake, None);
    let mut rule = MappingRule::simple(Action::Transpose { semitones: 5 });
    rule.conditions = Criteria { classes: vec![MessageClass::NoteOn], ..Default::default() };
    let mut r = route("on-only", &key, &out);
    r.mappings = vec![rule];
    engine.save_route(r).unwrap();
    fake.inject(&key.id, &[0x90, 60, 100]);
    fake.inject(&key.id, &[0x80, 60, 0]);
    expect_sent(&fake, &out.id, &[[0x90, 65, 100], [0x80, 65, 0]]);
}

/// A congested output may refuse new notes, but never the release of a note it
/// accepted.
#[test]
fn an_accepted_note_is_never_left_without_its_release_on_a_congested_output() {
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let slow = fake.add_output("Slow");
    fake.set_send_delay(&slow.id, Duration::from_millis(1));
    let engine = start(&fake, None);
    let mut settings = engine.snapshot().unwrap().config.settings;
    settings.rate_limit_per_sec = 100_000;
    engine.save_settings(settings).unwrap();
    engine.save_route(route("r", &key, &slow)).unwrap();
    // Far more than the 2048 queue holds, arriving at once. The extra message
    // between pairs makes the queue fill between a note and its release.
    for i in 0..2600u32 {
        let note = (i % 120) as u8;
        assert!(fake.inject(&key.id, &[0x90, note, 100]));
        assert!(fake.inject(&key.id, &[0x80, note, 0]));
        if i % 7 == 0 {
            fake.inject(&key.id, &[0xB0, 1, (i % 128) as u8]);
        }
    }
    wait("settled", || {
        let before = fake.sent(&slow.id).len();
        std::thread::sleep(Duration::from_millis(300));
        before > 0 && fake.sent(&slow.id).len() == before
    });
    let mut sounding = [0i32; 128];
    for m in fake.sent(&slow.id) {
        match m[0] {
            0x90 => sounding[m[1] as usize] = 1,
            0x80 => sounding[m[1] as usize] = 0,
            _ => {}
        }
    }
    let stuck: Vec<usize> = (0..128).filter(|&n| sounding[n] != 0).collect();
    assert!(stuck.is_empty(), "notes left sounding: {stuck:?}");
    let s = engine.snapshot().unwrap();
    assert!(s.counters.messages_queue_overflow_total > 0, "the queue never filled");
    assert_eq!(s.active_notes, 0);
}

#[test]
fn a_recording_exports_as_a_midi_file_and_keeps_the_original() {
    use midi_hub_engine::engine::smf::SmfType;
    let dir = temp("smf");
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let out = fake.add_output("Out");
    let engine = start(&fake, None);
    engine.save_route(route("r", &key, &out)).unwrap();
    let path = dir.join("take.mid");
    assert_eq!(engine.export_midi(&path, SmfType::Multi).unwrap_err().code, ErrorCode::MidiExportFailed);
    assert!(!path.exists(), "nothing is written for an empty recording");

    engine.record_start(false).unwrap();
    fake.inject(&key.id, &[0x90, 60, 100]);
    fake.inject(&key.id, &[0xF8]);
    fake.inject(&key.id, &[0x80, 60, 0]);
    wait("recorded", || engine.snapshot().unwrap().recorder.events == 3);
    engine.record_stop().unwrap();

    let summary = engine.export_midi(&path, SmfType::Multi).unwrap();
    assert_eq!((summary.events, summary.tracks, summary.omitted_real_time, summary.closed_notes), (2, 2, 1, 0));
    let bytes = std::fs::read(&path).unwrap();
    let smf = midly::Smf::parse(&bytes).unwrap();
    // The track is named after the device, not its internal id.
    assert!(matches!(
        smf.tracks[1][0].kind,
        midly::TrackEventKind::Meta(midly::MetaMessage::TrackName(n)) if n == b"Keys"
    ));
    let blocked = dir.join("take.mid").join("inside-a-file.mid");
    assert_eq!(engine.export_midi(&blocked, SmfType::Single).unwrap_err().code, ErrorCode::ConfigWriteFailed);
    assert_eq!(engine.snapshot().unwrap().recorder.events, 3, "the recording is untouched");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_backlog_is_attributed_to_the_output_that_has_it() {
    use midi_hub_engine::engine::runtime::Congestion;
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let fast = fake.add_output("Fast");
    let slow = fake.add_output("Slow");
    let broken = fake.add_output("Broken");
    fake.set_send_delay(&slow.id, Duration::from_millis(400));
    fake.set_fail_send(&broken.id, true);
    let engine = start(&fake, None);
    for o in [&fast, &slow, &broken] {
        engine.save_route(route(&o.name, &key, o)).unwrap();
    }
    let of = |id: &str| engine.snapshot().unwrap().outputs.into_iter().find(|o| o.endpoint == id).unwrap();
    // Open and idle outputs are listed before anything is sent.
    assert_eq!((of(&slow.id).state, of(&slow.id).sends, of(&slow.id).queue_capacity), (Congestion::Normal, 0, 2048));

    for n in 0..12u8 {
        fake.inject(&key.id, &[0x90, n, 100]);
    }
    // Nothing has completed yet, and the backlog is already visible.
    wait("elevated", || of(&slow.id).oldest_age_us >= 150_000);
    let s = of(&slow.id);
    assert!(s.queue_length > 0 && s.state >= Congestion::Delayed, "{s:?}");
    assert_eq!(of(&fast.id).state, Congestion::Normal);
    wait("critical", || of(&slow.id).state == Congestion::Critical);
    assert_eq!((of(&fast.id).state, of(&fast.id).queue_length), (Congestion::Normal, 0));
    wait("failures counted", || of(&broken.id).failed == 12);
    assert_eq!(of(&broken.id).state, Congestion::Normal, "failing is not the same as slow");

    wait("drained", || fake.sent(&slow.id).len() == 12);
    wait("recovered", || of(&slow.id).state == Congestion::Normal && of(&slow.id).oldest_age_us == 0);
    assert!(of(&slow.id).wait.max_us >= 1_000_000, "the worst wait is remembered");
}

#[test]
fn a_recording_is_bounded_by_size_and_can_always_be_loaded_again() {
    let dir = temp("recsize");
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let out = fake.add_output("Out");
    let engine = start(&fake, None);
    engine.save_route(route("r", &key, &out)).unwrap();
    let mut settings = engine.snapshot().unwrap().config.settings;
    settings.max_sysex_bytes = 1 << 20;
    engine.save_settings(settings).unwrap();
    let mut big = vec![0xF0];
    big.extend(std::iter::repeat_n(0x7F, (1 << 20) - 2));
    big.push(0xF7);
    engine.record_start(true).unwrap();
    for _ in 0..20 {
        fake.inject(&key.id, &big);
    }
    wait("stopped by size", || {
        let r = engine.snapshot().unwrap().recorder;
        r.full && !r.recording
    });
    let kept = engine.snapshot().unwrap().recorder.events;
    assert!((1..20).contains(&kept), "{kept} large messages were kept");
    let path = dir.join("take.json");
    engine.recording_save(&path).unwrap();
    assert!(std::fs::metadata(&path).unwrap().len() <= 32 * 1024 * 1024);
    assert_eq!(engine.recording_load(&path).unwrap(), kept);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_test_message_obeys_the_sysex_limit() {
    let fake = FakeBackend::new();
    let out = fake.add_output("Out");
    let engine = start(&fake, None);
    let mut big = vec![0xF0];
    big.extend(std::iter::repeat_n(1, 70_000));
    big.push(0xF7);
    assert_eq!(engine.send_test(&out.id, &big).unwrap_err().code, ErrorCode::SysexTooLarge);
    assert!(fake.sent(&out.id).is_empty());
}

#[test]
fn monitor_distinguishes_stages_and_never_affects_routing() {
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let out = fake.add_output("Out");
    let engine = start(&fake, None);
    let mut r = route("r", &key, &out);
    r.channel_mask = 1;
    engine.save_route(r).unwrap();
    fake.inject(&key.id, &[0x91, 60, 100]);
    fake.inject(&key.id, &[0xB0, 1, 0]);
    let has = |kind: &str| {
        let rows = serde_json::to_value(engine.monitor_fetch(0, 5000).rows).unwrap();
        rows.as_array().unwrap().iter().any(|r| r["kind"] == kind)
    };
    wait("every stage", || ["ingress", "egress", "filtered"].iter().all(|k| has(k)));

    // A slow display rate samples the view only; every message is still routed.
    let mut settings = engine.snapshot().unwrap().config.settings;
    settings.monitor_rate_per_sec = 50;
    settings.monitor_history = 100;
    engine.save_settings(settings).unwrap();
    for n in 0..120u8 {
        fake.inject(&key.id, &[0xB0, 1, n]);
    }
    wait("all routed", || fake.sent(&out.id).len() == 121);
    let batch = engine.monitor_fetch(0, 5000);
    assert!(batch.sampled_total > 0 && batch.rows.len() <= 100);
    assert!(engine.monitor_fetch(batch.last_seq, 10).rows.is_empty());
}

#[test]
fn persistence_survives_restart_with_backup_and_corruption_is_preserved() {
    let dir = temp("persist");
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let out = fake.add_output("Out");
    {
        let engine = start(&fake, Some(dir.clone()));
        engine.save_route(route("kept", &key, &out)).unwrap();
        engine.save_route(route("second", &key, &out)).unwrap();
    }
    {
        let engine = start(&fake, Some(dir.clone()));
        let s = engine.snapshot().unwrap();
        assert_eq!(s.routes.len(), 2);
        assert!(s.routes.iter().all(|r| r.state == RouteState::Active));
        assert!(s.load_warning.is_none());
    }
    // Corrupt the main file: the backup loads and the bad file is kept.
    std::fs::write(dir.join("config.json"), "{ truncated").unwrap();
    let engine = start(&fake, Some(dir.clone()));
    let s = engine.snapshot().unwrap();
    assert_eq!(s.routes.len(), 1);
    assert_eq!(s.load_warning.unwrap().code, ErrorCode::ConfigInvalid);
    let kept: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("config.invalid-"))
        .collect();
    assert_eq!(kept.len(), 1);
    drop(engine);
    // The log thread may still hold the folder; clean-up is not what is tested.
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn newer_schema_is_never_silently_overwritten() {
    let dir = temp("future");
    let future = r#"{"schemaVersion":99,"profiles":[]}"#;
    std::fs::write(dir.join("config.json"), future).unwrap();
    let engine = start(&FakeBackend::new(), Some(dir.clone()));
    assert_eq!(engine.snapshot().unwrap().load_warning.unwrap().code, ErrorCode::ConfigMigrationFailed);
    engine.create_profile("New", false).unwrap();
    let copies = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.to_string_lossy().contains("config.invalid-"))
        .map(|p| std::fs::read_to_string(p).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(copies, vec![future.to_string()]);
    drop(engine);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn write_failure_is_reported() {
    let dir = temp("readonly");
    let blocked = dir.join("not-a-folder");
    std::fs::write(&blocked, "file").unwrap();
    let engine = start(&FakeBackend::new(), Some(blocked));
    assert_eq!(engine.create_profile("X", false).unwrap_err().code, ErrorCode::ConfigWriteFailed);
    drop(engine);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn profile_export_import_is_validated_and_previewed() {
    let dir = temp("import");
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let out = fake.add_output("Keys");
    let engine = start(&fake, None);
    let mut r = route("loop", &key, &out);
    r.allow_cycle = true;
    engine.save_route(r).unwrap();
    let active = engine.snapshot().unwrap().config.active_profile_id;
    let path = dir.join("p.json");
    engine.export_profile(&active, &path).unwrap();
    let preview = engine.preview_import(&path).unwrap();
    assert_eq!((preview.routes.len(), preview.warnings.len()), (1, 1));
    assert_eq!(engine.snapshot().unwrap().config.profiles.len(), 1, "preview changes nothing");
    let id = engine.apply_import(&path).unwrap();
    let c = engine.snapshot().unwrap().config;
    assert_eq!(c.active_profile_id, active);
    let imported = c.profiles.iter().find(|p| p.id == id).unwrap();
    assert!(!imported.routes[0].enabled && !imported.routes[0].allow_cycle);

    let good: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let mutations: Vec<Box<dyn Fn(&mut Value)>> = vec![
        Box::new(|v| v["version"] = 2.into()),
        Box::new(|v| v["format"] = "other".into()),
        Box::new(|v| v["profile"]["routes"][0]["delayMs"] = (-1).into()),
        Box::new(|v| v["profile"]["routes"][0]["delayMs"] = 999_999.into()),
        Box::new(|v| v["profile"]["routes"][0]["channelMask"] = 70_000.into()),
        Box::new(|v| {
            let r = v["profile"]["routes"][0].clone();
            v["profile"]["routes"].as_array_mut().unwrap().push(r)
        }),
        Box::new(|v| v["profile"]["name"] = "".into()),
        Box::new(|v| v["profile"]["ports"] = serde_json::json!([{"id":"a","name":"x"},{"id":"b","name":"X"}])),
    ];
    for (i, mutate) in mutations.iter().enumerate() {
        let mut v = good.clone();
        mutate(&mut v);
        std::fs::write(&path, v.to_string()).unwrap();
        assert_eq!(engine.apply_import(&path).unwrap_err().code, ErrorCode::ProfileImportRejected, "mutation {i}");
    }
    for bad in ["{".to_string(), "x".repeat(3 * 1024 * 1024)] {
        std::fs::write(&path, bad).unwrap();
        assert_eq!(engine.preview_import(&path).unwrap_err().code, ErrorCode::ProfileImportRejected);
    }
    assert_eq!(engine.snapshot().unwrap().config.profiles.len(), 2);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn profile_switch_reports_missing_devices_and_silences_old_routes() {
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let out = fake.add_output("Out");
    let engine = start(&fake, None);
    let first = engine.snapshot().unwrap().config.active_profile_id;
    engine.save_route(route("r", &key, &out)).unwrap();
    let second = engine.create_profile("Second", true).unwrap();
    engine.switch_profile(&second, false).unwrap();
    fake.inject(&key.id, &[0x90, 60, 100]);
    wait("note", || fake.sent(&out.id).len() == 1);
    let third = engine.create_profile("Empty", false).unwrap();
    engine.switch_profile(&third, false).unwrap();
    wait("released", || fake.sent(&out.id).len() == 2);
    fake.remove(&out.id);
    assert_eq!(engine.preview_switch(&first).unwrap(), vec!["r".to_string()]);
    assert!(engine.switch_profile(&first, false).is_err());
    engine.switch_profile(&first, true).unwrap();
    assert!(engine.delete_profile(&first).is_err());
    engine.delete_profile(&third).unwrap();
}

#[test]
fn virtual_ports_need_a_provider() {
    let engine = start(&FakeBackend::new(), None);
    let port = PortDef { name: "X".into(), ..Default::default() };
    assert_eq!(engine.create_port(port).unwrap_err().code, ErrorCode::VirtualProviderNotInstalled);
    assert!(!engine.snapshot().unwrap().virtual_provider);
}

#[test]
fn virtual_port_lifecycle_with_a_provider() {
    let dir = temp("ports");
    let fake = FakeBackend::with_provider();
    let key = fake.add_input("Keys");
    let engine = start(&fake, Some(dir.clone()));
    let kept = engine.create_port(PortDef { name: "Hub A".into(), persistent: true, ..Default::default() }).unwrap();
    engine.create_port(PortDef { name: "Temp".into(), ..Default::default() }).unwrap();
    assert_eq!(
        engine.create_port(PortDef { name: "hub a".into(), ..Default::default() }).unwrap_err().code,
        ErrorCode::EndpointNameConflict
    );
    assert!(engine.create_port(PortDef { name: "x".repeat(32), ..Default::default() }).is_err());
    let s = engine.snapshot().unwrap();
    let out = s.endpoints.iter().find(|e| e.endpoint.id == format!("fake:{kept}:out")).unwrap().endpoint.clone();
    let rid = engine.save_route(route("to port", &key, &out)).unwrap().id;
    fake.inject(&key.id, &[0xF8]);
    wait("to port", || fake.sent(&out.id).len() == 1);

    engine.set_port_muted(&kept, true).unwrap();
    assert_eq!(state_of(&engine.snapshot().unwrap(), &rid), RouteState::Muted);
    engine.set_port_muted(&kept, false).unwrap();
    engine.rename_port(&kept, "Hub B").unwrap();
    let s = engine.snapshot().unwrap();
    assert_eq!(state_of(&s, &rid), RouteState::Active);
    assert_eq!(s.config.active().routes[0].destination.name, "Hub B");
    engine.shutdown();

    let again = FakeBackend::with_provider();
    again.add_input("Keys");
    let engine = start(&again, Some(dir.clone()));
    let s = engine.snapshot().unwrap();
    assert_eq!(s.published_ports, vec![kept.clone()], "only persistent ports return");
    assert_eq!(state_of(&s, &rid), RouteState::Active);
    engine.delete_port(&kept, false).unwrap();
    assert_eq!(state_of(&engine.snapshot().unwrap(), &rid), RouteState::Unresolved);
    drop(engine);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn record_save_load_play_and_stop() {
    let dir = temp("rec");
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let out = fake.add_output("Out");
    let engine = start(&fake, None);
    engine.set_listening(&key.id, true).unwrap();
    engine.record_start(false).unwrap();
    fake.inject(&key.id, &[0x90, 60, 100]);
    fake.inject(&key.id, &[0xF0, 1, 0xF7]);
    std::thread::sleep(Duration::from_millis(40));
    fake.inject(&key.id, &[0xB0, 1, 2]);
    wait("captured", || engine.snapshot().unwrap().recorder.events == 2);
    engine.record_stop().unwrap();
    let path = dir.join("r.json");
    engine.recording_save(&path).unwrap();
    assert_eq!(engine.recording_load(&path).unwrap(), 2);
    assert!(fake.sent(&out.id).is_empty(), "nothing plays until asked");
    engine.play(&out.id, 1.0, false).unwrap();
    // The recording ends with a held note, which playback releases.
    wait("playback", || fake.sent(&out.id).len() == 3 && !engine.snapshot().unwrap().recorder.playing);
    assert_eq!(fake.sent(&out.id)[2], vec![0x80, 60, 0]);
    engine.play(&out.id, 4.0, true).unwrap();
    std::thread::sleep(Duration::from_millis(80));
    engine.panic(None).unwrap();
    wait("stopped", || !engine.snapshot().unwrap().recorder.playing);
    assert!(engine.play(&out.id, 9.0, false).is_err());
    std::fs::write(
        &path,
        r#"{"format":"midi-hub-recording","version":1,"createdMs":0,"events":[{"tUs":0,"source":"x","bytes":[1]}]}"#,
    )
    .unwrap();
    assert!(engine.recording_load(&path).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn test_send_preview_and_report_are_safe() {
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let out = fake.add_output("Out");
    let engine = start(&fake, None);
    let mut r = route("r", &key, &out);
    r.mappings = vec![MappingRule::simple(Action::Transpose { semitones: 1 })];
    let preview =
        engine.preview(midi_hub_engine::engine::runtime::PreviewInput { route: r, bytes: vec![0x90, 60, 100] }).unwrap();
    assert_eq!(preview.outputs[0].bytes, vec![0x90, 61, 100]);
    assert!(fake.sent(&out.id).is_empty(), "preview never sends");
    engine.send_test(&out.id, &[0x90, 60, 90]).unwrap();
    wait("test note", || fake.sent(&out.id).len() == 2);
    assert_eq!(fake.sent(&out.id)[1], vec![0x80, 60, 0]);
    assert!(engine.send_test(&out.id, &[0xFF]).is_err());
    assert!(engine.send_test(&out.id, &[1, 2]).is_err());
    engine.set_listening(&key.id, true).unwrap();
    fake.inject(&key.id, &[0xF0, 0x11, 0x22, 0x33, 0xF7]);
    wait("sysex", || engine.snapshot().unwrap().counters.sysex_bytes_received_total == 5);
    let report = midi_hub_engine::diagnostics::report(&engine.snapshot().unwrap());
    assert!(report.contains("\"version\": \"1.0.0\""));
    assert!(!report.contains("\"bytes\""), "no payloads in the report");
    if let Ok(home) = std::env::var("USERPROFILE") {
        assert!(!report.contains(&home));
    }
}

#[test]
fn stress_fan_out_is_bounded_and_accounts_for_every_message() {
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let engine = start(&fake, None);
    let mut settings = engine.snapshot().unwrap().config.settings;
    settings.rate_limit_per_sec = 100_000;
    engine.save_settings(settings).unwrap();
    let outs: Vec<_> = (0..16).map(|i| fake.add_output(&format!("O{i}"))).collect();
    for o in &outs {
        engine.save_route(route(&o.name, &key, o)).unwrap();
    }
    for i in 0..20_000u32 {
        fake.inject(&key.id, &[0xB0, 1, (i % 128) as u8]);
        if i % 1000 == 999 {
            std::thread::sleep(Duration::from_millis(30));
        }
    }
    // Wait until the queues are idle.
    let mut last = (0, 0);
    wait("stress", || {
        std::thread::sleep(Duration::from_millis(1500));
        let c = engine.snapshot().unwrap().counters;
        let now = (c.messages_sent_total, c.messages_received_total);
        std::mem::replace(&mut last, now) == now
    });
    let s = engine.snapshot().unwrap();
    println!(
        "stress: sent={} overflow={} latency={:?} high water in={} out={}",
        s.counters.messages_sent_total,
        s.counters.messages_queue_overflow_total,
        s.latency,
        s.queues.ingress_high_water,
        s.queues.output_high_water
    );
    // Nothing disappears silently: every input is either routed to all sixteen
    // outputs or counted as dropped (at ingress once, or per full output queue).
    let ingress_dropped = 20_000 - s.counters.messages_received_total;
    let output_dropped = s.counters.messages_queue_overflow_total - ingress_dropped;
    assert_eq!(s.counters.messages_sent_total + output_dropped + 16 * ingress_dropped, 320_000);
    assert!(s.queues.output_high_water <= s.queues.output_capacity);
    assert!(s.queues.ingress_high_water <= s.queues.ingress_capacity);
}

#[test]
fn piano_workspace_fans_one_keyboard_to_four_ports() {
    let plain = start(&FakeBackend::new(), None);
    let source = EndpointRef { id: "fake:in:Keys".into(), name: "Keys".into() };
    assert_eq!(plain.create_piano_workspace(source.clone()).unwrap_err().code, ErrorCode::VirtualProviderNotInstalled);

    let fake = FakeBackend::with_provider();
    fake.add_input("Keys");
    let engine = start(&fake, None);
    assert!(engine.create_piano_workspace(source).unwrap().is_empty());
    let s = engine.snapshot().unwrap();
    assert_eq!(s.config.active().name, "Piano Workspace");
    assert_eq!(s.routes.len(), 4);
    assert!(s.routes.iter().all(|r| r.state == RouteState::Active));
}

#[test]
fn port_that_other_programs_cannot_see_is_rolled_back() {
    let engine = Engine::start(EngineOptions {
        config_dir: None,
        backends: vec![Box::new(FakeBackend::with_provider())],
        power_events: false,
        port_verifier: Some(Box::new(|| Ok(vec![]))),
        on_change: None,
    })
    .unwrap();
    let err = engine.create_port(PortDef { name: "Ghost".into(), ..Default::default() }).unwrap_err();
    assert_eq!(err.code, ErrorCode::EndpointCreateFailed);
    let s = engine.snapshot().unwrap();
    assert!(s.published_ports.is_empty() && s.config.active().ports.is_empty());
}

#[test]
fn state_changes_are_announced() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let count = Arc::new(AtomicUsize::new(0));
    let seen = count.clone();
    let engine = Engine::start(EngineOptions {
        config_dir: None,
        backends: vec![Box::new(FakeBackend::new())],
        power_events: false,
        port_verifier: None,
        on_change: Some(Arc::new(move || {
            seen.fetch_add(1, Ordering::SeqCst);
        })),
    })
    .unwrap();
    let before = count.load(Ordering::SeqCst);
    engine.set_paused(true).unwrap();
    assert!(count.load(Ordering::SeqCst) > before);
}

#[test]
fn a_device_windows_hides_from_this_process_is_reported() {
    // What a newly started program would list.
    let fresh = Arc::new(std::sync::Mutex::new(vec![]));
    let seen = fresh.clone();
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let out = fake.add_output("Out");
    let engine = Engine::start(EngineOptions {
        config_dir: None,
        backends: vec![Box::new(fake.clone())],
        power_events: false,
        port_verifier: Some(Box::new(move || Ok(seen.lock().unwrap().clone()))),
        on_change: None,
    })
    .unwrap();
    let id = engine.save_route(route("r", &key, &out)).unwrap().id;
    fake.remove(&key.id);
    wait("removal", || state_of(&engine.snapshot().unwrap(), &id) == RouteState::Unresolved);

    // Really unplugged: nobody lists it, nothing to report.
    assert!(engine.check_stale_devices().unwrap().is_empty());
    // Plugged in again, but only new processes can see it. Nothing is claimed
    // while the device list is still settling.
    *fresh.lock().unwrap() = vec!["keys".into(), "Unrelated".into()];
    assert!(engine.check_stale_devices().unwrap().is_empty(), "a change was just handled");
    wait("settled", || !engine.check_stale_devices().unwrap().is_empty());
    assert_eq!(engine.check_stale_devices().unwrap(), vec!["Keys".to_string()]);
    assert_eq!(engine.snapshot().unwrap().stale_devices, vec!["Keys".to_string()]);
    // The report disappears as soon as the device resolves.
    fake.add_input("Keys");
    wait("back", || state_of(&engine.snapshot().unwrap(), &id) == RouteState::Active);
    assert!(engine.snapshot().unwrap().stale_devices.is_empty());
}

#[test]
fn slow_loops_are_caught_with_default_limits() {
    let fake = FakeBackend::new();
    let echo_in = fake.add_input("Echo");
    let echo_out = fake.add_output("Echo");
    let key = fake.add_input("Keys");
    let out = fake.add_output("Out");
    let engine = start(&fake, None);
    let mut looped = route("loop", &echo_in, &echo_out);
    looped.allow_cycle = true;
    let looped = engine.save_route(looped).unwrap().id;
    let normal = engine.save_route(route("normal", &key, &out)).unwrap().id;

    // Another program echoing one message back: no loop visible in the graph.
    for _ in 0..450 {
        fake.inject(&key.id, &[0x90, 60, 100]);
    }
    wait("repeat trip", || state_of(&engine.snapshot().unwrap(), &normal) == RouteState::Tripped);
    // A mix of messages circling on an acknowledged loop.
    for n in 0..900u32 {
        fake.inject(&echo_in.id, &[0xB0, (n % 20) as u8, (n % 7) as u8]);
    }
    wait("loop trip", || state_of(&engine.snapshot().unwrap(), &looped) == RouteState::Tripped);
}

#[test]
fn busy_but_healthy_traffic_does_not_trip() {
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let out = fake.add_output("Out");
    let engine = start(&fake, None);
    let id = engine.save_route(route("r", &key, &out)).unwrap().id;
    // A full DIN cable of changing controller data plus fast clock and a chord.
    for n in 0..1100u32 {
        fake.inject(&key.id, &[0xB0, 1 + (n / 128) as u8, (n % 128) as u8]);
    }
    for _ in 0..130 {
        fake.inject(&key.id, &[0xF8]);
    }
    wait("sent", || fake.sent(&out.id).len() == 1230);
    assert_eq!(state_of(&engine.snapshot().unwrap(), &id), RouteState::Active);
}

#[test]
fn listeners_hear_when_the_device_list_has_settled() {
    let last = Arc::new(std::sync::Mutex::new(Instant::now()));
    let seen = last.clone();
    let fake = FakeBackend::new();
    let engine = Engine::start(EngineOptions {
        config_dir: None,
        backends: vec![Box::new(fake.clone())],
        power_events: false,
        port_verifier: None,
        on_change: Some(Arc::new(move || *seen.lock().unwrap() = Instant::now())),
    })
    .unwrap();
    let begin = Instant::now();
    fake.add_input("Keys");
    // The list is read after a quiet period and looked at again later; the last
    // announcement must come after that second look.
    wait("second look", || last.lock().unwrap().duration_since(begin) >= Duration::from_millis(4300));
    drop(engine);
}

#[test]
fn releasing_notes_does_not_discard_messages_that_are_already_due() {
    let dir = temp("due");
    let fake = FakeBackend::new();
    let out = fake.add_output("Slow");
    // Later messages are still queued when the playback ends and releases notes.
    fake.set_send_delay(&out.id, Duration::from_millis(150));
    let engine = start(&fake, None);
    let events: Vec<_> = [[0x90u8, 60, 100], [0xB0, 1, 1], [0xB0, 1, 2], [0xB0, 1, 3]]
        .iter()
        .map(|b| serde_json::json!({"tUs": 0, "source": "x", "bytes": b}))
        .collect();
    let file = serde_json::json!({"format": "midi-hub-recording", "version": 1, "createdMs": 0, "events": events});
    let path = dir.join("r.json");
    std::fs::write(&path, file.to_string()).unwrap();
    engine.recording_load(&path).unwrap();
    engine.play(&out.id, 1.0, false).unwrap();
    wait("everything", || fake.sent(&out.id).len() >= 5);
    let sent = fake.sent(&out.id);
    assert_eq!(sent, vec![vec![0x90, 60, 100], vec![0xB0, 1, 1], vec![0xB0, 1, 2], vec![0xB0, 1, 3], vec![0x80, 60, 0]]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn stopping_a_route_cancels_its_delayed_messages() {
    let fake = FakeBackend::new();
    let key = fake.add_input("Keys");
    let out = fake.add_output("Out");
    let engine = start(&fake, None);
    let mut delayed = route("delayed", &key, &out);
    delayed.delay_ms = 3000;
    let id = engine.save_route(delayed).unwrap().id;
    // A second route keeps the output open.
    engine.save_route(route("direct", &key, &out)).unwrap();
    // No note is held: cancelling must not depend on note tracking.
    fake.inject(&key.id, &[0xB0, 1, 9]);
    wait("direct copy", || !fake.sent(&out.id).is_empty());
    engine.set_route_muted(&id, true).unwrap();
    std::thread::sleep(Duration::from_millis(3500));
    assert_eq!(fake.sent(&out.id), vec![vec![0xB0, 1, 9]]);
}
