//! Cases taken from the specification's appendices (see
//! scripts/extract-fixtures.mjs). Each runs through the real route pipeline.
use midi_hub_engine::core::{EndpointRef, Message};
use midi_hub_engine::engine::filter::{Criteria, FilterAction, FilterChain, FilterMode, FilterRule};
use midi_hub_engine::engine::mapping::{Action, MappingRule, ValueOp};
use midi_hub_engine::engine::pipeline::{process, Stage};
use midi_hub_engine::engine::route::Route;
use serde_json::Value;

fn vectors(kind: &str) -> Vec<Value> {
    let all: Value = serde_json::from_str(include_str!("../../../tests/midi-vectors/spec-vectors.json")).unwrap();
    all[kind].as_array().unwrap().clone()
}
fn triple(v: &Value) -> (u8, u8, u8) {
    (v[0].as_u64().unwrap() as u8, v[1].as_u64().unwrap() as u8, v[2].as_u64().unwrap() as u8)
}
fn route(actions: Vec<Action>) -> Route {
    let end = |n: &str| EndpointRef { id: n.into(), name: n.into() };
    let mut r = Route::new("test", end("in"), end("out"));
    r.mappings = actions.into_iter().map(MappingRule::simple).collect();
    r.validate().unwrap();
    r
}

#[test]
fn appendix_a_note_cases() {
    let r = route(vec![Action::Transpose { semitones: 12 }, Action::ScaleVelocity { factor: 0.8, offset: 0, min: 0, max: 127 }]);
    let cases = vectors("note");
    assert_eq!(cases.len(), 252);
    for c in cases {
        let (ch, n, v) = triple(&c["input"]);
        let (ech, en, ev) = triple(&c["expected"]);
        let input = Message::note_on(ch - 1, n, v);
        let before = input.clone();
        let out = process(&r, &input, None).outputs;
        assert_eq!(out, vec![Message::note_on(ech - 1, en, ev)], "{}", c["id"]);
        assert_eq!(input, before);
    }
}

#[test]
fn appendix_a_cc_inversion_cases() {
    let cases = vectors("cc");
    assert_eq!(cases.len(), 280);
    for c in cases {
        let (ch, cc, v) = triple(&c["input"]);
        let (_, _, ev) = triple(&c["expected"]);
        let mut r = route(vec![Action::MapCc { number: None, value: ValueOp::Invert }]);
        r.mappings[0].conditions = Criteria { channels: vec![ch], controllers: vec![cc], ..Default::default() };
        let out = process(&r, &Message::control_change(ch - 1, cc, v), None).outputs;
        assert_eq!(out, vec![Message::control_change(ch - 1, cc, ev)], "{}", c["id"]);
    }
}

#[test]
fn appendix_a_pitch_bend_cases() {
    let r = route(vec![Action::PitchBend { offset: 512, scale: 1.0 }]);
    let cases = vectors("pitchBend");
    assert_eq!(cases.len(), 48);
    for c in cases {
        let ch = c["channel"].as_u64().unwrap() as u8 - 1;
        let input = Message::pitch_bend(ch, c["input"].as_u64().unwrap() as u16);
        let expected = c["expected"].as_u64().unwrap() as u16;
        let out = process(&r, &input, None).outputs;
        assert_eq!(out.len(), 1);
        assert_eq!((out[0].channel(), out[0].pitch_value()), (Some(ch), Some(expected)), "{}", c["id"]);
    }
}

#[test]
fn appendix_o_note_matrix() {
    let cases = vectors("mapMatrix");
    assert_eq!(cases.len(), 360);
    for c in cases {
        let actions = match c["rule"].as_str().unwrap() {
            "identity" => vec![],
            "transpose-plus-12" => vec![Action::Transpose { semitones: 12 }],
            "transpose-minus-12" => vec![Action::Transpose { semitones: -12 }],
            other => panic!("unknown rule {other}"),
        };
        let (ch, n, v) = triple(&c["input"]);
        let (ech, en, ev) = triple(&c["expected"]);
        let out = process(&route(actions), &Message::note_on(ch - 1, n, v), None).outputs;
        assert_eq!(out, vec![Message::note_on(ech - 1, en, ev)], "{}", c["id"]);
    }
}

#[test]
fn appendix_p_cc_matrix() {
    let cases = vectors("ccMatrix");
    assert_eq!(cases.len(), 240);
    for c in cases {
        let value = match c["rule"].as_str().unwrap() {
            "identity" => ValueOp::Keep,
            "invert" => ValueOp::Invert,
            other => panic!("unknown rule {other}"),
        };
        let (ch, cc, v) = triple(&c["input"]);
        let (ech, ecc, ev) = triple(&c["expected"]);
        let out =
            process(&route(vec![Action::MapCc { number: None, value }]), &Message::control_change(ch - 1, cc, v), None).outputs;
        assert_eq!(out, vec![Message::control_change(ech - 1, ecc, ev)], "{}", c["id"]);
    }
}

#[test]
fn excluded_message_names_the_filter_stage() {
    let mut r = route(vec![]);
    r.filter = FilterChain {
        mode: FilterMode::BlockList,
        rules: vec![FilterRule {
            id: "f".into(),
            name: "no sustain".into(),
            enabled: true,
            action: FilterAction::Block,
            criteria: Criteria { controllers: vec![64], ..Default::default() },
        }],
    };
    let p = process(&r, &Message::control_change(0, 64, 127), None);
    assert!(p.outputs.is_empty());
    assert_eq!(p.blocked_at, Some(Stage::InputFilter));
    assert_eq!(p.blocked_rule.as_deref(), Some("no sustain"));
    assert_eq!(process(&r, &Message::control_change(0, 1, 127), None).outputs.len(), 1);
}
