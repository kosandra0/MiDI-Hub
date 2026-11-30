//! Backend abstractions. The routing engine knows nothing about any driver or
//! Windows API beyond these traits.
pub mod fake;
#[cfg(windows)]
pub mod windows;
#[cfg(windows)]
pub mod winmm;

use crate::core::{BackendStatus, Endpoint, ErrorCode, Message, MidiEvent, Result};
use std::sync::Arc;

/// Something an input session produced.
#[derive(Debug)]
pub enum Inbound {
    Message(MidiEvent),
    Error { source: String, code: ErrorCode },
}

/// Called from device callback threads. Must never block.
pub type EventSink = Arc<dyn Fn(Inbound) + Send + Sync>;
/// Called when the set of devices may have changed. Must never block.
pub type ChangeSink = Arc<dyn Fn() + Send + Sync>;

/// An open input; dropping it stops callbacks and releases the device.
pub trait InputConnection: Send {}

/// An open output; dropping it releases the device.
pub trait OutputConnection: Send {
    fn send(&mut self, message: &Message) -> Result<()>;
}

pub struct InputOptions {
    pub max_sysex: usize,
}

pub trait MidiBackend: Send {
    /// Prefix of every endpoint id this backend owns, e.g. `winmm`.
    fn id(&self) -> &'static str;
    fn status(&self) -> BackendStatus;
    fn enumerate(&mut self) -> Result<Vec<Endpoint>>;
    fn open_input(&mut self, id: &str, options: InputOptions, sink: EventSink) -> Result<Box<dyn InputConnection>>;
    fn open_output(&mut self, id: &str) -> Result<Box<dyn OutputConnection>>;
    /// Register for device arrival/removal. Returns false if unsupported.
    fn watch(&mut self, _on_change: ChangeSink) -> bool {
        false
    }
    fn virtual_provider(&mut self) -> Option<&mut dyn VirtualEndpointProvider> {
        None
    }
}

/// A provider that can publish genuine Windows-visible ports.
pub trait VirtualEndpointProvider {
    /// Publish a port. Its endpoints are `<backend>:<port_id>:in` / `:out`.
    fn create_port(&mut self, port_id: &str, name: &str) -> Result<()>;
    fn remove_port(&mut self, port_id: &str) -> Result<()>;
    /// (port id, name) of ports currently published by this process.
    fn ports(&self) -> Vec<(String, String)>;
}
