//! Ordered pass/block rules. The first enabled matching rule decides; if none
//! matches, block-list mode passes and allow-list mode blocks.
use crate::core::{Message, MessageClass};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Range {
    pub min: u16,
    pub max: u16,
}
impl Range {
    pub fn contains(&self, v: u16) -> bool {
        v >= self.min && v <= self.max
    }
}

/// Every present condition must hold. A condition on a field the message does
/// not have (e.g. a note range against a CC) makes the rule not match.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Criteria {
    pub classes: Vec<MessageClass>,
    /// UI numbering, 1-16.
    pub channels: Vec<u8>,
    pub note_range: Option<Range>,
    pub notes: Vec<u8>,
    pub exclude_notes: Vec<u8>,
    /// Applies to Note On only, so that releases are never stranded.
    pub velocity: Option<Range>,
    pub controllers: Vec<u8>,
    pub exclude_controllers: Vec<u8>,
    pub cc_value: Option<Range>,
    pub program: Option<Range>,
    pub pitch: Option<Range>,
    /// Bytes following F0.
    pub sysex_prefix: Vec<u8>,
}

impl Criteria {
    pub fn matches(&self, m: &Message) -> bool {
        use MessageClass as C;
        let class = m.class();
        if !self.classes.is_empty() && !self.classes.contains(&class) {
            return false;
        }
        if !self.channels.is_empty() && !m.channel().is_some_and(|c| self.channels.contains(&(c + 1))) {
            return false;
        }
        if self.note_range.is_some() || !self.notes.is_empty() || !self.exclude_notes.is_empty() {
            let Some(n) = m.note() else { return false };
            if self.note_range.is_some_and(|r| !r.contains(n as u16))
                || (!self.notes.is_empty() && !self.notes.contains(&n))
                || self.exclude_notes.contains(&n)
            {
                return false;
            }
        }
        if self.velocity.is_some_and(|r| class != C::NoteOn || !r.contains(m.data2() as u16)) {
            return false;
        }
        let wants_cc = !self.controllers.is_empty() || !self.exclude_controllers.is_empty() || self.cc_value.is_some();
        if wants_cc
            && (class != C::ControlChange
                || (!self.controllers.is_empty() && !self.controllers.contains(&m.data1()))
                || self.exclude_controllers.contains(&m.data1())
                || self.cc_value.is_some_and(|r| !r.contains(m.data2() as u16)))
        {
            return false;
        }
        if let Some(r) = self.program {
            if class != C::ProgramChange || !r.contains(m.data1() as u16) {
                return false;
            }
        }
        if let Some(r) = self.pitch {
            if !m.pitch_value().is_some_and(|v| r.contains(v)) {
                return false;
            }
        }
        if !self.sysex_prefix.is_empty() && (class != C::Sysex || !m.bytes()[1..].starts_with(&self.sysex_prefix)) {
            return false;
        }
        true
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.channels.iter().any(|c| !(1..=16).contains(c)) {
            return Err("channels must be 1-16".into());
        }
        for (name, list) in [
            ("note", &self.notes),
            ("excluded note", &self.exclude_notes),
            ("controller", &self.controllers),
            ("excluded controller", &self.exclude_controllers),
        ] {
            if list.len() > 128 || list.iter().any(|v| *v > 127) {
                return Err(format!("{name} values must be 0-127"));
            }
        }
        for (name, range, limit) in [
            ("note", self.note_range, 127u16),
            ("velocity", self.velocity, 127),
            ("CC value", self.cc_value, 127),
            ("program", self.program, 127),
            ("pitch bend", self.pitch, 16383),
        ] {
            if range.is_some_and(|r| r.min > r.max || r.max > limit) {
                return Err(format!("{name} range must satisfy 0 <= min <= max <= {limit}"));
            }
        }
        if self.sysex_prefix.len() > 16 || self.sysex_prefix.iter().any(|b| *b > 127) {
            return Err("SysEx prefix is at most 16 data bytes".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FilterAction {
    #[default]
    Block,
    Pass,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FilterMode {
    #[default]
    BlockList,
    AllowList,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FilterRule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub action: FilterAction,
    pub criteria: Criteria,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FilterChain {
    pub mode: FilterMode,
    pub rules: Vec<FilterRule>,
}

pub struct FilterVerdict<'a> {
    pub pass: bool,
    /// The deciding rule; `None` means the mode default applied.
    pub rule: Option<&'a FilterRule>,
}

impl FilterChain {
    pub fn evaluate(&self, m: &Message) -> FilterVerdict<'_> {
        match self.rules.iter().find(|r| r.enabled && r.criteria.matches(m)) {
            Some(r) => FilterVerdict { pass: r.action == FilterAction::Pass, rule: Some(r) },
            None => FilterVerdict { pass: self.mode == FilterMode::BlockList, rule: None },
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.rules.len() > 256 {
            return Err("at most 256 filter rules".into());
        }
        self.rules.iter().try_for_each(|r| r.criteria.validate())
    }
}
