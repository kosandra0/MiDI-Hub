use super::filter::FilterChain;
use super::mapping::{validate_chain, MappingRule};
use crate::core::{EndpointRef, RouteId};
use serde::{Deserialize, Serialize};

pub const MAX_DELAY_MS: u32 = 10_000;
/// Windows' built-in software synth: routes into it are what makes the PC audible.
pub const PC_SYNTH: &str = "Microsoft GS Wavetable Synth";

pub const BUS_PREFIX: &str = "bus:";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Route {
    pub id: RouteId,
    pub name: String,
    pub source: EndpointRef,
    pub destination: EndpointRef,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub filter: FilterChain,
    #[serde(default)]
    pub mappings: Vec<MappingRule>,
    #[serde(default)]
    pub post_filter: FilterChain,
    /// Bit 0 = channel 1. System messages are unaffected.
    #[serde(default = "all_channels")]
    pub channel_mask: u16,
    #[serde(default)]
    pub delay_ms: u32,
    /// The user acknowledged that this route takes part in a loop.
    #[serde(default)]
    pub allow_cycle: bool,
    #[serde(default)]
    pub created_ms: u64,
    #[serde(default)]
    pub modified_ms: u64,
}
fn yes() -> bool {
    true
}
fn all_channels() -> u16 {
    0xFFFF
}

impl Route {
    pub fn new(name: &str, source: EndpointRef, destination: EndpointRef) -> Route {
        let now = crate::core::now_ms();
        Route {
            id: crate::core::new_id("route"),
            name: name.into(),
            source,
            destination,
            enabled: true,
            muted: false,
            filter: Default::default(),
            mappings: vec![],
            post_filter: Default::default(),
            channel_mask: 0xFFFF,
            delay_ms: 0,
            allow_cycle: false,
            created_ms: now,
            modified_ms: now,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        let text = |s: &str, max: usize| !s.trim().is_empty() && s.chars().count() <= max && !s.chars().any(char::is_control);
        if !text(&self.id, 80) {
            return Err("route id is missing or too long".into());
        }
        if !text(&self.name, 80) {
            return Err("route name must be 1-80 characters".into());
        }
        if !text(&self.source.id, 160) || !text(&self.destination.id, 160) {
            return Err("choose a source and a destination".into());
        }
        if self.source.name.len() > 256 || self.destination.name.len() > 256 {
            return Err("endpoint name is too long".into());
        }
        if self.delay_ms > MAX_DELAY_MS {
            return Err(format!("delay must be 0-{MAX_DELAY_MS} ms"));
        }
        self.filter.validate()?;
        self.post_filter.validate()?;
        validate_chain(&self.mappings)
    }
}
