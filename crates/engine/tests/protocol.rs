//! Parser, filter, mapping, curve, graph, breaker and note-safety behaviour.
use midi_hub_engine::core::parser::{Parsed, StreamParser};
use midi_hub_engine::core::{EndpointRef, ErrorCode, Message, MessageClass};
use midi_hub_engine::engine::filter::{Criteria, FilterAction, FilterChain, FilterMode, FilterRule, Range};
use midi_hub_engine::engine::graph::{cycle_path, cyclic_routes};
use midi_hub_engine::engine::guard::{Breaker, Limits, Trip};
use midi_hub_engine::engine::mapping::*;
use midi_hub_engine::engine::notes::{panic_messages, NoteTracker, Release};
use midi_hub_engine::engine::route::Route;
use midi_hub_engine::engine::stats::LatencyRing;
use std::time::{Duration, Instant};

fn parse(chunks: &[&[u8]], max: usize) -> Vec<Parsed> {
    let mut p = StreamParser::new(max);
    let mut out = vec![];
    for c in chunks {
        p.push(c, &mut out);
    }
    out
}
fn msg(b: &[u8]) -> Parsed {
    Parsed::Message(Message::new(b).unwrap())
}

#[test]
fn rejects_malformed_messages() {
    for bad in
        [&[][..], &[0x90], &[0x90, 1], &[0x90, 1, 2, 3], &[0x90, 0x80, 1], &[0xF0, 1], &[0xF0, 0x90, 0xF7], &[0xF4], &[0x10, 1]]
    {
        assert!(Message::new(bad).is_none(), "{bad:?}");
    }
}

#[test]
fn velocity_zero_is_note_off_but_raw_bytes_remain() {
    let m = Message::new(&[0x90, 60, 0]).unwrap();
    assert_eq!(m.class(), MessageClass::NoteOff);
    assert_eq!(m.bytes(), [0x90, 60, 0]);
    assert_eq!(m.normalized().bytes(), [0x80, 60, 0]);
}

#[test]
fn running_status_realtime_interleave_and_chunked_sysex() {
    assert_eq!(parse(&[&[0x90, 60, 100, 61, 0xF8, 90]], 64), vec![msg(&[0x90, 60, 100]), msg(&[0xF8]), msg(&[0x90, 61, 90])]);
    assert_eq!(parse(&[&[0xF0, 0x7E, 1], &[0xFE, 2], &[0xF7]], 64), vec![msg(&[0xFE]), msg(&[0xF0, 0x7E, 1, 2, 0xF7])]);
}

#[test]
fn oversized_and_incomplete_sysex_are_reported_and_recovered() {
    let out = parse(&[&[0xF0, 1, 2, 3, 4, 5, 0xF7, 0x80, 1, 2]], 4);
    assert_eq!(out, vec![Parsed::Error(ErrorCode::SysexTooLarge), msg(&[0x80, 1, 2])]);
    let out = parse(&[&[0xF0, 1, 0x90, 1, 2]], 64);
    assert_eq!(out, vec![Parsed::Error(ErrorCode::SysexIncomplete), msg(&[0x90, 1, 2])]);
    let mut p = StreamParser::new(64);
    p.push(&[0xF0, 1], &mut vec![]);
    assert_eq!(p.abort(), Some(ErrorCode::SysexIncomplete));
    assert!(!p.in_sysex());
}

#[test]
fn parser_never_panics_and_only_emits_valid_messages() {
    // Deterministic pseudo-random fuzz.
    let mut x = 0x1234_5678_9abc_def0u64;
    for round in 0..4000 {
        let mut p = StreamParser::new(1 + round % 40);
        let mut data = vec![];
        for _ in 0..(round % 97) {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            data.push((x >> 24) as u8);
        }
        let mut out = vec![];
        p.push(&data, &mut out);
        for o in out {
            if let Parsed::Message(m) = o {
                assert!(Message::new(m.bytes()).is_some());
                assert!(m.bytes().len() <= 40);
            }
        }
    }
}

fn rule(action: FilterAction, criteria: Criteria) -> FilterRule {
    FilterRule { id: "r".into(), name: "r".into(), enabled: true, action, criteria }
}

#[test]
fn filter_order_and_modes() {
    let chain = FilterChain {
        mode: FilterMode::AllowList,
        rules: vec![
            rule(FilterAction::Block, Criteria { notes: vec![60], ..Default::default() }),
            rule(FilterAction::Pass, Criteria { channels: vec![1], ..Default::default() }),
        ],
    };
    assert!(!chain.evaluate(&Message::note_on(0, 60, 1)).pass);
    assert!(chain.evaluate(&Message::note_on(0, 61, 1)).pass);
    assert!(!chain.evaluate(&Message::note_on(1, 61, 1)).pass);
    assert!(FilterChain::default().evaluate(&Message::note_on(1, 61, 1)).pass);
}

#[test]
fn velocity_filter_never_strands_note_off() {
    let c = Criteria { velocity: Some(Range { min: 1, max: 20 }), ..Default::default() };
    assert!(c.matches(&Message::note_on(0, 1, 10)));
    assert!(!c.matches(&Message::note_off(0, 1, 10)));
    assert!(!c.matches(&Message::note_on(0, 1, 0)));
}

#[test]
fn sysex_prefix_clock_and_range_criteria() {
    let c = Criteria { sysex_prefix: vec![0x43], ..Default::default() };
    assert!(c.matches(&Message::new(&[0xF0, 0x43, 1, 0xF7]).unwrap()));
    assert!(!c.matches(&Message::new(&[0xF0, 0x41, 1, 0xF7]).unwrap()));
    let clock = Criteria { classes: vec![MessageClass::SystemRealTime], ..Default::default() };
    assert!(clock.matches(&Message::new(&[0xF8]).unwrap()));
    assert!(Criteria { channels: vec![17], ..Default::default() }.validate().is_err());
    assert!(Criteria { note_range: Some(Range { min: 9, max: 3 }), ..Default::default() }.validate().is_err());
}

#[test]
fn curves_are_monotonic_bounded_and_keep_notes_sounding() {
    let custom = Curve::Custom { points: vec![(0, 0), (64, 100), (127, 127)] };
    for c in [Curve::Linear, Curve::Soft, Curve::Hard, Curve::Exponential, Curve::Logarithmic, custom] {
        assert_eq!(c.apply(0), 0);
        assert_eq!(c.apply(127), 127, "{c:?}");
        let mut last = 0;
        for v in 1..=127 {
            let o = c.apply(v);
            assert!((1..=127).contains(&o) && o >= last, "{c:?} {v}->{o}");
            last = o;
        }
    }
    assert_eq!(Curve::Linear.apply(64), 64);
}

#[test]
fn mapping_chain_duplicate_block_and_sysex_safety() {
    let rules = vec![MappingRule::simple(Action::Duplicate { count: 2, channel: None, transpose: 12 })];
    let out = apply_chain(&rules, &Message::note_on(0, 60, 9), None);
    assert_eq!(out.iter().map(|m| m.data1()).collect::<Vec<_>>(), vec![60, 72, 84]);
    let many: Vec<_> = (0..4).map(|_| MappingRule::simple(Action::Duplicate { count: 8, channel: None, transpose: 0 })).collect();
    assert_eq!(apply_chain(&many, &Message::note_on(0, 60, 9), None).len(), MAX_OUTPUTS);

    let sysex = Message::new(&[0xF0, 1, 2, 0xF7]).unwrap();
    let hostile = vec![
        MappingRule::simple(Action::Transpose { semitones: 5 }),
        MappingRule::simple(Action::SetChannel { channel: 5 }),
        MappingRule::simple(Action::FixedVelocity { velocity: 5 }),
    ];
    assert_eq!(apply_chain(&hostile, &sysex, None), vec![sysex]);

    let mut only_ch2 = MappingRule::simple(Action::Block);
    only_ch2.conditions.channels = vec![2];
    only_ch2.on_no_match = NoMatch::Block;
    let mut trace = vec![];
    assert!(apply_chain(&[only_ch2], &Message::note_on(1, 1, 1), Some(&mut trace)).is_empty());
    assert!(trace[0].matched);
}

#[test]
fn mapping_bounds_hold_for_every_input() {
    let rules = vec![
        MappingRule::simple(Action::Transpose { semitones: 127 }),
        MappingRule::simple(Action::ScaleVelocity { factor: 50.0, offset: -300, min: 0, max: 127 }),
        MappingRule::simple(Action::MapCc { number: None, value: ValueOp::Offset { amount: 900 } }),
        MappingRule::simple(Action::PitchBend { offset: -16383, scale: 40.0 }),
    ];
    validate_chain(&rules).unwrap();
    for status in 0x80u8..=0xEF {
        for d in 0..=127u8 {
            let bytes = if (0xC0..=0xDF).contains(&status) { vec![status, d] } else { vec![status, d, 127 - d] };
            let m = Message::new(&bytes).unwrap();
            for o in apply_chain(&rules, &m, None) {
                assert!(Message::new(o.bytes()).is_some());
                if m.class() == MessageClass::NoteOn {
                    assert_eq!(o.class(), MessageClass::NoteOn);
                }
            }
        }
    }
}

#[test]
fn rejects_non_monotonic_or_out_of_range_rules() {
    let bad = |a| validate_chain(&[MappingRule::simple(a)]).is_err();
    assert!(bad(Action::VelocityCurve { curve: Curve::Custom { points: vec![(0, 100), (127, 1)] } }));
    assert!(bad(Action::SetChannel { channel: 0 }));
    assert!(bad(Action::Duplicate { count: 9, channel: None, transpose: 0 }));
    assert!(bad(Action::PitchBend { offset: 0, scale: f64::NAN }));
}

fn r(from: &str, to: &str) -> Route {
    let e = |id: &str, n: &str| EndpointRef { id: id.into(), name: n.into() };
    Route::new(&format!("{from}>{to}"), e(&format!("in:{from}"), from), e(&format!("out:{to}"), to))
}

#[test]
fn cycles_are_found_and_fanout_is_not_a_cycle() {
    let fanout = vec![r("key", "a"), r("key", "b"), r("a", "c")];
    assert!(cyclic_routes(&fanout).is_empty());
    let mut loopy = vec![r("a", "b"), r("b", "c"), r("c", "a"), r("c", "d")];
    assert_eq!(cyclic_routes(&loopy).len(), 3);
    assert_eq!(cycle_path(&loopy, &loopy[0]).unwrap(), vec!["a", "b", "c", "a"]);
    loopy[1].enabled = false;
    assert!(cyclic_routes(&loopy).is_empty());
    assert_eq!(cyclic_routes(&[r("port", "port")]).len(), 1);
}

#[test]
fn breaker_trips_once_for_every_spec_rate() {
    let start = Instant::now();
    for rate in [100u32, 250, 500, 1000, 2500, 5000, 10000] {
        let at = |i: u32| start + Duration::from_micros(i as u64 * 1_000_000 / rate as u64);
        let limits = Limits { total: rate / 2, identical: u32::MAX };
        let mut b = Breaker::default();
        let trips = (0..rate).filter(|i| b.record(at(*i), *i as u64, limits).is_some()).count();
        assert_eq!(trips, 1, "rate {rate}");
        assert!(b.tripped());
        b.reset();
        assert!(!b.tripped());
        // The same rate under the limit never trips, across several seconds.
        let roomy = Limits { total: rate + 1, identical: u32::MAX };
        assert!((0..rate * 3).all(|i| b.record(at(i), i as u64, roomy).is_none()));
    }
}

#[test]
fn breaker_limits_repeats_and_is_stricter_on_loops() {
    let now = Instant::now();
    let normal = Limits::new(3000, false);
    let on_loop = Limits::new(3000, true);
    assert_eq!((normal.total, normal.identical, on_loop.total), (3000, 300, 500));
    let mut b = Breaker::default();
    assert!((0..300).all(|_| b.record(now, 7, normal).is_none()));
    assert_eq!(b.record(now, 7, normal), Some(Trip::Repeats));
    let mut b = Breaker::default();
    assert!((0..500u64).all(|i| b.record(now, i, on_loop).is_none()));
    assert_eq!(b.record(now, 501, on_loop), Some(Trip::Flood));
}

#[test]
fn tracked_notes_release_exactly_once() {
    let mut t = NoteTracker::default();
    t.sent("r1", "o", (0, 60), &Message::note_on(0, 60, 100));
    t.sent("r1", "o", (0, 61), &Message::note_on(0, 61, 100));
    assert_eq!(t.release_key("r1", "o", (0, 61), &Message::note_on(0, 61, 0)), Release::Send(1));
    assert_eq!(t.release_key("r1", "o", (0, 99), &Message::note_off(0, 99, 0)), Release::Untracked);
    // A release from a route that never played the note leaves it alone.
    assert_eq!(t.release_key("r9", "o", (0, 60), &Message::note_off(0, 60, 0)), Release::StillHeld);
    t.sent("r1", "o", (0, 64), &Message::control_change(0, 64, 127));
    t.sent("r2", "o", (1, 10), &Message::note_on(1, 10, 1));
    let released: Vec<_> = t.release(|r, _| r == "r1").messages.into_iter().map(|x| x.2).collect();
    assert_eq!(released, vec![Message::note_off(0, 60, 0), Message::control_change(0, 64, 0)]);
    assert_eq!(t.len(), 1);
    assert!(panic_messages().iter().all(|m| m.status() != 0xFF));
    assert_eq!(panic_messages().len(), 48);
}

#[test]
fn latency_percentiles() {
    let mut l: LatencyRing = LatencyRing::default();
    (1..=100).for_each(|v| l.push(v));
    let s = l.summary();
    assert_eq!((s.median_us, s.p95_us, s.p99_us, s.max_us), (50, 95, 99, 100));
}
