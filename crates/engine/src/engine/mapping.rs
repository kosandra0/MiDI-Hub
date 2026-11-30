//! Ordered, deterministic transformations with saturating arithmetic.
use super::filter::Criteria;
use crate::core::{Message, MessageClass};
use serde::{Deserialize, Serialize};

pub const MAX_OUTPUTS: usize = 32;
pub const MAX_DUPLICATES: u8 = 8;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Curve {
    Linear,
    Soft,
    Hard,
    Exponential,
    Logarithmic,
    /// Points of (input, output); output must never fall.
    Custom {
        points: Vec<(u8, u8)>,
    },
}

impl Curve {
    /// Maps a Note On velocity. Zero stays zero; a sounding note never becomes
    /// zero, which would turn it into a Note Off.
    pub fn apply(&self, v: u8) -> u8 {
        if v == 0 {
            return 0;
        }
        let x = v.min(127) as f64 / 127.0;
        let y = match self {
            Curve::Linear => x,
            Curve::Soft => x.powf(0.65),
            Curve::Hard => x.powf(1.6),
            Curve::Exponential => ((3.0 * x).exp() - 1.0) / (3.0f64.exp() - 1.0),
            Curve::Logarithmic => (1.0 + 9.0 * x).ln() / 10.0f64.ln(),
            Curve::Custom { points } => interpolate(points, v) / 127.0,
        };
        (y * 127.0).round().clamp(1.0, 127.0) as u8
    }
}

fn interpolate(points: &[(u8, u8)], v: u8) -> f64 {
    let Some(first) = points.first() else { return v as f64 };
    if v <= first.0 {
        return first.1 as f64;
    }
    for w in points.windows(2) {
        let (a, b) = (w[0], w[1]);
        if v <= b.0 {
            let t = v.saturating_sub(a.0) as f64 / b.0.saturating_sub(a.0).max(1) as f64;
            return a.1 as f64 + t * (b.1 as f64 - a.1 as f64);
        }
    }
    points[points.len() - 1].1 as f64
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ValueOp {
    Keep,
    Invert,
    Fixed {
        value: u8,
    },
    Offset {
        amount: i16,
    },
    Scale {
        factor: f64,
    },
    /// Linear remap of an input range to an output range (may be reversed).
    Remap {
        in_min: u8,
        in_max: u8,
        out_min: u8,
        out_max: u8,
    },
}

impl ValueOp {
    pub fn apply(&self, v: u8) -> u8 {
        let r: f64 = match *self {
            ValueOp::Keep => v as f64,
            ValueOp::Invert => 127.0 - v as f64,
            ValueOp::Fixed { value } => value as f64,
            ValueOp::Offset { amount } => v as f64 + amount as f64,
            ValueOp::Scale { factor } => v as f64 * factor,
            ValueOp::Remap { in_min, in_max, out_min, out_max } => {
                let c = v.clamp(in_min, in_max.max(in_min));
                let t = (c - in_min) as f64 / in_max.saturating_sub(in_min).max(1) as f64;
                out_min as f64 + t * (out_max as f64 - out_min as f64)
            }
        };
        r.round().clamp(0.0, 127.0) as u8
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Action {
    /// `channel` is 1-16.
    SetChannel {
        channel: u8,
    },
    Transpose {
        semitones: i16,
    },
    MapNote {
        to: u8,
    },
    /// Shift matched notes so that `from_low` lands on `to_low`.
    MapNoteRange {
        from_low: u8,
        to_low: u8,
    },
    ScaleVelocity {
        factor: f64,
        offset: i16,
        min: u8,
        max: u8,
    },
    VelocityCurve {
        curve: Curve,
    },
    FixedVelocity {
        velocity: u8,
    },
    /// Change a Control Change number and/or value.
    MapCc {
        number: Option<u8>,
        value: ValueOp,
    },
    MapProgram {
        program: u8,
    },
    PitchBend {
        offset: i32,
        scale: f64,
    },
    Block,
    /// Emit extra copies, optionally on another channel (1-16) / transposed.
    Duplicate {
        count: u8,
        channel: Option<u8>,
        transpose: i16,
    },
    NormalizeNoteOff,
}

impl Action {
    /// Actions that do not apply to a message type leave it unchanged. SysEx is
    /// never altered by a generic value rule.
    fn apply(&self, m: &Message, out: &mut Vec<Message>) {
        use MessageClass as C;
        let class = m.class();
        let is_note = m.note().is_some();
        let mapped = match self {
            Action::SetChannel { channel } => m.with_channel(channel.saturating_sub(1)),
            Action::Transpose { semitones } if is_note => m.with_data(1, m.data1() as i32 + *semitones as i32),
            Action::MapNote { to } if is_note => m.with_data(1, *to as i32),
            Action::MapNoteRange { from_low, to_low } if is_note => {
                m.with_data(1, m.data1() as i32 - *from_low as i32 + *to_low as i32)
            }
            Action::ScaleVelocity { factor, offset, min, max } if class == C::NoteOn => {
                let v = (m.data2() as f64 * factor + *offset as f64).round();
                let low = (*min).clamp(1, 127) as f64;
                let high = ((*max).clamp(1, 127) as f64).max(low);
                m.with_data(2, v.max(low).min(high) as i32)
            }
            Action::VelocityCurve { curve } if class == C::NoteOn => m.with_data(2, curve.apply(m.data2()) as i32),
            Action::FixedVelocity { velocity } if class == C::NoteOn => m.with_data(2, (*velocity).clamp(1, 127) as i32),
            Action::MapCc { number, value } if class == C::ControlChange => {
                let n = number.unwrap_or(m.data1());
                m.with_data(1, n as i32).with_data(2, value.apply(m.data2()) as i32)
            }
            Action::MapProgram { program } if class == C::ProgramChange => m.with_data(1, *program as i32),
            Action::PitchBend { offset, scale } if class == C::PitchBend => {
                let centred = m.pitch_value().unwrap_or(8192) as f64 - 8192.0;
                let v = (centred * scale).round() as i64 + 8192 + *offset as i64;
                Message::pitch_bend(m.channel().unwrap_or(0), v.clamp(0, 16383) as u16)
            }
            Action::Block => return,
            Action::Duplicate { count, channel, transpose } => {
                out.push(m.clone());
                for i in 1..=(*count).min(MAX_DUPLICATES) {
                    let mut d = m.clone();
                    if let Some(c) = channel {
                        d = d.with_channel(c.saturating_sub(1));
                    }
                    if is_note && *transpose != 0 {
                        d = d.with_data(1, d.data1() as i32 + *transpose as i32 * i as i32);
                    }
                    out.push(d);
                }
                return;
            }
            Action::NormalizeNoteOff => m.normalized(),
            _ => m.clone(),
        };
        out.push(mapped);
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NoMatch {
    #[default]
    Pass,
    Block,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MappingRule {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub conditions: Criteria,
    pub action: Action,
    #[serde(default)]
    pub on_no_match: NoMatch,
}
fn yes() -> bool {
    true
}

impl MappingRule {
    pub fn simple(action: Action) -> Self {
        MappingRule {
            id: String::new(),
            name: String::new(),
            enabled: true,
            conditions: Default::default(),
            action,
            on_no_match: NoMatch::Pass,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MappingStep {
    pub rule_id: String,
    pub rule_name: String,
    pub matched: bool,
    pub before: Vec<u8>,
    pub after: Vec<Vec<u8>>,
}

/// Apply the chain in list order (the order is the priority).
pub fn apply_chain(rules: &[MappingRule], input: &Message, mut trace: Option<&mut Vec<MappingStep>>) -> Vec<Message> {
    let mut current = vec![input.clone()];
    for rule in rules.iter().filter(|r| r.enabled) {
        let mut next = Vec::with_capacity(current.len());
        for m in &current {
            let matched = rule.conditions.matches(m);
            let start = next.len();
            if matched {
                rule.action.apply(m, &mut next);
            } else if rule.on_no_match == NoMatch::Pass {
                next.push(m.clone());
            }
            next.truncate(MAX_OUTPUTS);
            if let Some(t) = trace.as_deref_mut() {
                t.push(MappingStep {
                    rule_id: rule.id.clone(),
                    rule_name: rule.name.clone(),
                    matched,
                    before: m.bytes().to_vec(),
                    after: next[start.min(next.len())..].iter().map(|x| x.bytes().to_vec()).collect(),
                });
            }
        }
        current = next;
        if current.is_empty() {
            break;
        }
    }
    current
}

pub fn validate_chain(rules: &[MappingRule]) -> Result<(), String> {
    if rules.len() > 128 {
        return Err("at most 128 mapping rules".into());
    }
    let seven = |v: u8, what: &str| if v > 127 { Err(format!("{what} must be 0-127")) } else { Ok(()) };
    let channel = |c: u8| if (1..=16).contains(&c) { Ok(()) } else { Err("channel must be 1-16".to_string()) };
    let finite =
        |f: f64| if f.is_finite() && f.abs() <= 1000.0 { Ok(()) } else { Err("scale factor is out of range".to_string()) };
    for r in rules {
        r.conditions.validate()?;
        match &r.action {
            Action::SetChannel { channel: c } => channel(*c)?,
            Action::Transpose { semitones } if !(-127..=127).contains(semitones) => {
                return Err("transpose must be -127..127".into())
            }
            Action::MapNote { to } => seven(*to, "note")?,
            Action::MapNoteRange { from_low, to_low } => {
                seven(*from_low, "note")?;
                seven(*to_low, "note")?
            }
            Action::ScaleVelocity { factor, min, max, .. } => {
                finite(*factor)?;
                seven(*max, "velocity")?;
                if min > max {
                    return Err("velocity minimum exceeds maximum".into());
                }
            }
            Action::FixedVelocity { velocity } => seven(*velocity, "velocity")?,
            Action::VelocityCurve { curve: Curve::Custom { points } } => {
                if points.len() < 2 || points.len() > 32 {
                    return Err("a custom curve needs 2-32 points".into());
                }
                if points.iter().any(|p| p.0 > 127 || p.1 > 127) || points.windows(2).any(|w| w[1].0 <= w[0].0 || w[1].1 < w[0].1)
                {
                    return Err("curve points must rise in input and never fall in output".into());
                }
            }
            Action::MapCc { number, value } => {
                number.map_or(Ok(()), |n| seven(n, "controller"))?;
                match value {
                    ValueOp::Fixed { value } => seven(*value, "value")?,
                    ValueOp::Scale { factor } => finite(*factor)?,
                    ValueOp::Remap { in_min, in_max, out_min, out_max } => {
                        for v in [in_min, in_max, out_min, out_max] {
                            seven(*v, "value")?;
                        }
                        if in_min > in_max {
                            return Err("input minimum exceeds maximum".into());
                        }
                    }
                    _ => {}
                }
            }
            Action::MapProgram { program } => seven(*program, "program")?,
            Action::PitchBend { offset, scale } => {
                finite(*scale)?;
                if !(-16383..=16383).contains(offset) {
                    return Err("pitch offset is out of range".into());
                }
            }
            Action::Duplicate { count, channel: c, transpose } => {
                if *count == 0 || *count > MAX_DUPLICATES {
                    return Err(format!("duplicate count must be 1-{MAX_DUPLICATES}"));
                }
                if !(-127..=127).contains(transpose) {
                    return Err("transpose must be -127..127".into());
                }
                c.map_or(Ok(()), channel)?;
            }
            _ => {}
        }
    }
    Ok(())
}
