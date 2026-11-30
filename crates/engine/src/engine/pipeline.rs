//! The pure per-route processing path:
//! channel mask -> input filter -> mapping -> post filter.
use super::mapping::{apply_chain, MappingStep};
use super::route::Route;
use crate::core::Message;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    ChannelMask,
    InputFilter,
    Mapping,
    PostFilter,
}

impl Stage {
    pub fn label(self) -> &'static str {
        match self {
            Stage::ChannelMask => "channel mask",
            Stage::InputFilter => "input filter",
            Stage::Mapping => "mapping",
            Stage::PostFilter => "post filter",
        }
    }
}

#[derive(Debug)]
pub struct Processed {
    pub outputs: Vec<Message>,
    /// Stage that removed the message when nothing is emitted.
    pub blocked_at: Option<Stage>,
    pub blocked_rule: Option<String>,
    pub mapped: bool,
}

pub fn process(route: &Route, input: &Message, trace: Option<&mut Vec<MappingStep>>) -> Processed {
    let blocked =
        |stage, rule: Option<String>| Processed { outputs: vec![], blocked_at: Some(stage), blocked_rule: rule, mapped: false };
    if input.channel().is_some_and(|c| route.channel_mask & (1 << c) == 0) {
        return blocked(Stage::ChannelMask, None);
    }
    let v = route.filter.evaluate(input);
    if !v.pass {
        return blocked(Stage::InputFilter, v.rule.map(|r| r.name.clone()));
    }
    let mut outputs = apply_chain(&route.mappings, input, trace);
    if outputs.is_empty() {
        return blocked(Stage::Mapping, None);
    }
    let mapped = outputs.len() != 1 || outputs[0] != *input;
    let mut rule = None;
    outputs.retain(|m| {
        let v = route.post_filter.evaluate(m);
        if !v.pass {
            rule = v.rule.map(|r| r.name.clone());
        }
        v.pass
    });
    if outputs.is_empty() {
        return blocked(Stage::PostFilter, rule);
    }
    Processed { outputs, blocked_at: None, blocked_rule: None, mapped }
}
