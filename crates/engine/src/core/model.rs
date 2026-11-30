use super::message::Message;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

pub type EndpointId = String;
pub type RouteId = String;

/// Generated once and persisted; unique, not security sensitive.
pub fn new_id(prefix: &str) -> String {
    use std::hash::{BuildHasher, Hasher};
    static N: AtomicU64 = AtomicU64::new(0);
    let mut parts = [0u64; 2];
    for p in parts.iter_mut() {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(N.fetch_add(1, Ordering::Relaxed));
        h.write_u128(SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
        *p = h.finish();
    }
    format!("{prefix}-{:016x}{:08x}", parts[0], parts[1] as u32)
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// FNV-1a, for fingerprints that must not change between builds.
pub fn fnv1a(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf29ce484222325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x100000001b3))
}

/// Direction from MIDI Hub's perspective.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Direction {
    /// MIDI Hub receives from this endpoint (a route source).
    Source,
    /// MIDI Hub sends to this endpoint (a route destination).
    Destination,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EndpointKind {
    /// A device reported by the operating system.
    System,
    /// A Windows-visible port created by MIDI Hub through a provider.
    Virtual,
    /// A node inside MIDI Hub; invisible to other applications.
    Internal,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Endpoint {
    pub id: EndpointId,
    pub name: String,
    pub backend: String,
    pub direction: Direction,
    pub kind: EndpointKind,
    /// More than one present device has the same identity.
    #[serde(default)]
    pub ambiguous: bool,
}

impl Endpoint {
    pub fn to_ref(&self) -> EndpointRef {
        EndpointRef { id: self.id.clone(), name: self.name.clone() }
    }
}

/// What a profile remembers about an endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct EndpointRef {
    pub id: EndpointId,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    pub midi1_io: bool,
    pub midi2_ump: bool,
    pub enumeration: bool,
    pub virtual_create_remove: bool,
    pub persistent_endpoints: bool,
    /// Whether several applications can always open one device at once.
    pub multi_client: bool,
    pub endpoint_mute: bool,
    pub stable_identity: bool,
    pub max_sysex_bytes: u32,
    pub timestamps: bool,
    pub hotplug_notifications: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendStatus {
    pub id: String,
    pub name: String,
    /// ready | unavailable | unsupportedOs | notImplemented | notInstalled | notIncluded | failed
    pub state: String,
    pub detail: String,
    pub version: Option<String>,
    pub capabilities: Option<Capabilities>,
}

#[derive(Debug, Clone)]
pub struct MidiEvent {
    pub seq: u64,
    pub source: EndpointId,
    /// Monotonic receive time.
    pub received: Instant,
    pub message: Message,
    /// Internal forwarding hops (buses), for loop protection.
    pub hops: u8,
}

impl MidiEvent {
    pub fn new(source: impl Into<EndpointId>, message: Message) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(1);
        MidiEvent { seq: SEQ.fetch_add(1, Ordering::Relaxed), source: source.into(), received: Instant::now(), message, hops: 0 }
    }
}
