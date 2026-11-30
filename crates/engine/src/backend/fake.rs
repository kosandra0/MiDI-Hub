//! Deterministic in-memory backend for tests. It is never registered by the
//! application and its endpoints are never shown as real ones.
use super::*;
use crate::core::{Capabilities, Direction, EndpointKind, MidiError};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

#[derive(Default)]
struct State {
    endpoints: Vec<Endpoint>,
    sinks: HashMap<String, EventSink>,
    sent: HashMap<String, Vec<Message>>,
    fail_open: HashSet<String>,
    fail_send: HashSet<String>,
    send_delay: HashMap<String, Duration>,
    open_outputs: HashSet<String>,
    ports: Vec<(String, String)>,
    watcher: Option<ChangeSink>,
}

/// Cloneable control handle; one clone goes into the engine.
#[derive(Clone, Default)]
pub struct FakeBackend {
    state: Arc<Mutex<State>>,
    provider: bool,
}

fn endpoint(id: &str, name: &str, direction: Direction) -> Endpoint {
    Endpoint { id: id.into(), name: name.into(), backend: "fake".into(), direction, kind: EndpointKind::System, ambiguous: false }
}

impl FakeBackend {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn with_provider() -> Self {
        FakeBackend { provider: true, ..Default::default() }
    }
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn add_input(&self, name: &str) -> Endpoint {
        self.add(endpoint(&format!("fake:in:{name}"), name, Direction::Source))
    }
    pub fn add_output(&self, name: &str) -> Endpoint {
        self.add(endpoint(&format!("fake:out:{name}"), name, Direction::Destination))
    }
    fn add(&self, e: Endpoint) -> Endpoint {
        self.lock().endpoints.push(e.clone());
        self.changed();
        e
    }
    pub fn remove(&self, id: &str) {
        {
            let mut s = self.lock();
            s.endpoints.retain(|e| e.id != id);
            s.sinks.remove(id);
        }
        self.changed();
    }
    fn changed(&self) {
        let w = self.lock().watcher.clone();
        if let Some(w) = w {
            w()
        }
    }
    /// Deliver bytes as if the device sent them. False if the input is closed.
    pub fn inject(&self, id: &str, bytes: &[u8]) -> bool {
        let sink = self.lock().sinks.get(id).cloned();
        match (sink, Message::new(bytes)) {
            (Some(sink), Some(m)) => {
                sink(Inbound::Message(MidiEvent::new(id, m)));
                true
            }
            _ => false,
        }
    }
    pub fn sent(&self, id: &str) -> Vec<Vec<u8>> {
        self.lock().sent.get(id).map(|v| v.iter().map(|m| m.bytes().to_vec()).collect()).unwrap_or_default()
    }
    pub fn clear_sent(&self) {
        self.lock().sent.clear();
    }
    pub fn is_input_open(&self, id: &str) -> bool {
        self.lock().sinks.contains_key(id)
    }
    pub fn is_output_open(&self, id: &str) -> bool {
        self.lock().open_outputs.contains(id)
    }
    pub fn set_fail_open(&self, id: &str, fail: bool) {
        set(&mut self.lock().fail_open, id, fail)
    }
    pub fn set_fail_send(&self, id: &str, fail: bool) {
        set(&mut self.lock().fail_send, id, fail)
    }
    pub fn set_send_delay(&self, id: &str, delay: Duration) {
        self.lock().send_delay.insert(id.into(), delay);
    }
}

fn set(s: &mut HashSet<String>, id: &str, on: bool) {
    if on {
        s.insert(id.into());
    } else {
        s.remove(id);
    }
}

struct Input {
    id: String,
    state: Arc<Mutex<State>>,
}
impl InputConnection for Input {}
impl Drop for Input {
    fn drop(&mut self) {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).sinks.remove(&self.id);
    }
}

struct Output {
    id: String,
    state: Arc<Mutex<State>>,
}
impl OutputConnection for Output {
    fn send(&mut self, message: &Message) -> Result<()> {
        let delay = self.state.lock().unwrap_or_else(|e| e.into_inner()).send_delay.get(&self.id).copied();
        if let Some(d) = delay {
            std::thread::sleep(d);
        }
        let mut s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if s.fail_send.contains(&self.id) || !s.endpoints.iter().any(|e| e.id == self.id) {
            return Err(MidiError::new(ErrorCode::OutputSendFailed, "fake send failure").endpoint(&self.id));
        }
        s.sent.entry(self.id.clone()).or_default().push(message.clone());
        Ok(())
    }
}
impl Drop for Output {
    fn drop(&mut self) {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).open_outputs.remove(&self.id);
    }
}

impl MidiBackend for FakeBackend {
    fn id(&self) -> &'static str {
        "fake"
    }
    fn status(&self) -> BackendStatus {
        BackendStatus {
            id: "fake".into(),
            name: "Test backend".into(),
            state: "ready".into(),
            detail: "In-memory test double".into(),
            version: None,
            capabilities: Some(Capabilities {
                midi1_io: true,
                enumeration: true,
                virtual_create_remove: self.provider,
                ..Default::default()
            }),
        }
    }
    fn enumerate(&mut self) -> Result<Vec<Endpoint>> {
        Ok(self.lock().endpoints.clone())
    }
    fn open_input(&mut self, id: &str, _: InputOptions, sink: EventSink) -> Result<Box<dyn InputConnection>> {
        let mut s = self.lock();
        if s.fail_open.contains(id) {
            return Err(MidiError::new(ErrorCode::DeviceBusy, "device is busy").endpoint(id));
        }
        if !s.endpoints.iter().any(|e| e.id == id) {
            return Err(MidiError::new(ErrorCode::EndpointNotFound, "no such input").endpoint(id));
        }
        s.sinks.insert(id.into(), sink);
        Ok(Box::new(Input { id: id.into(), state: self.state.clone() }))
    }
    fn open_output(&mut self, id: &str) -> Result<Box<dyn OutputConnection>> {
        let mut s = self.lock();
        if s.fail_open.contains(id) {
            return Err(MidiError::new(ErrorCode::DeviceBusy, "device is busy").endpoint(id));
        }
        if !s.endpoints.iter().any(|e| e.id == id) {
            return Err(MidiError::new(ErrorCode::EndpointNotFound, "no such output").endpoint(id));
        }
        s.open_outputs.insert(id.into());
        Ok(Box::new(Output { id: id.into(), state: self.state.clone() }))
    }
    fn watch(&mut self, on_change: ChangeSink) -> bool {
        self.lock().watcher = Some(on_change);
        true
    }
    fn virtual_provider(&mut self) -> Option<&mut dyn VirtualEndpointProvider> {
        if self.provider {
            Some(self)
        } else {
            None
        }
    }
}

impl VirtualEndpointProvider for FakeBackend {
    fn create_port(&mut self, port_id: &str, name: &str) -> Result<()> {
        let mut s = self.lock();
        if s.ports.iter().any(|p| p.1.eq_ignore_ascii_case(name)) {
            return Err(MidiError::new(ErrorCode::EndpointNameConflict, "name already in use"));
        }
        s.ports.push((port_id.into(), name.into()));
        for (suffix, direction) in [("in", Direction::Source), ("out", Direction::Destination)] {
            let mut e = endpoint(&format!("fake:{port_id}:{suffix}"), name, direction);
            e.kind = EndpointKind::Virtual;
            s.endpoints.push(e);
        }
        Ok(())
    }
    fn remove_port(&mut self, port_id: &str) -> Result<()> {
        let mut s = self.lock();
        if !s.ports.iter().any(|p| p.0 == port_id) {
            return Err(MidiError::new(ErrorCode::EndpointNotFound, "no such port"));
        }
        s.ports.retain(|p| p.0 != port_id);
        let prefix = format!("fake:{port_id}:");
        s.endpoints.retain(|e| !e.id.starts_with(&prefix));
        s.sinks.retain(|k, _| !k.starts_with(&prefix));
        Ok(())
    }
    fn ports(&self) -> Vec<(String, String)> {
        self.lock().ports.clone()
    }
}
