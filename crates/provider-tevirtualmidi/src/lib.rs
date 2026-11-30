//! Virtual ports through a separately installed teVirtualMIDI driver. See the
//! crate README: this is excluded from public builds until licensed.
//!
//! Safety invariants: a port's callback context lives until
//! `virtualMIDIClosePort` has returned (it waits for running callbacks), and no
//! lock taken by the callback is held while closing.
#![cfg(windows)]
use midi_hub_engine::backend::*;
use midi_hub_engine::core::*;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Arc, Mutex};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

const FLAG_PARSE_RX: u32 = 1;
const FLAG_PARSE_TX: u32 = 2;
const MAX_SYSEX: u32 = 65_536;

type Port = *mut c_void;
// SAFETY (all signatures below): taken from the vendor's header; the pointers
// returned by GetProcAddress are only ever called through these types.
type DataCallback = unsafe extern "system" fn(Port, *const u8, u32, usize);
type CreatePort = unsafe extern "system" fn(*const u16, Option<DataCallback>, usize, u32, u32) -> Port;
type ClosePort = unsafe extern "system" fn(Port);
type SendData = unsafe extern "system" fn(Port, *const u8, u32) -> i32;
type GetVersion = unsafe extern "system" fn(*mut u16, *mut u16, *mut u16, *mut u16) -> *const u16;

#[derive(Clone, Copy)]
struct Api {
    create: CreatePort,
    close: ClosePort,
    send: SendData,
    driver_version: Option<GetVersion>,
}

impl Api {
    fn load() -> Option<Api> {
        let name: Vec<u16> = "teVirtualMIDI.dll\0".encode_utf16().collect();
        // SAFETY: loading by name from System32 only; symbols are cast to the
        // vendor's documented signatures. The library stays loaded.
        unsafe {
            let library = LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            if library.is_null() {
                return None;
            }
            macro_rules! symbol {
                ($n:literal, $t:ty) => {
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $t>(GetProcAddress(library, $n.as_ptr().cast())?)
                };
            }
            Some(Api {
                create: symbol!(c"virtualMIDICreatePortEx2", CreatePort),
                close: symbol!(c"virtualMIDIClosePort", ClosePort),
                send: symbol!(c"virtualMIDISendData", SendData),
                driver_version: GetProcAddress(library, c"virtualMIDIGetDriverVersion".as_ptr().cast())
                    .map(|f| std::mem::transmute::<unsafe extern "system" fn() -> isize, GetVersion>(f)),
            })
        }
    }
    fn version(&self) -> Option<String> {
        let f = self.driver_version?;
        let (mut a, mut b, mut c, mut d) = (0u16, 0u16, 0u16, 0u16);
        // SAFETY: four valid out pointers.
        unsafe { f(&mut a, &mut b, &mut c, &mut d) };
        (a != 0).then(|| format!("{a}.{b}.{c}.{d}"))
    }
}

struct Listener {
    source: String,
    max_sysex: usize,
    sink: EventSink,
}
#[derive(Default)]
struct Context {
    listener: Mutex<Option<Listener>>,
}

unsafe extern "system" fn received(_port: Port, data: *const u8, length: u32, instance: usize) {
    if data.is_null() || length == 0 {
        return;
    }
    // SAFETY: instance is the Context registered for this port.
    let context = unsafe { &*(instance as *const Context) };
    let guard = context.listener.lock().unwrap_or_else(|e| e.into_inner());
    let Some(l) = guard.as_ref() else { return };
    // SAFETY: the driver provides `length` readable bytes.
    let bytes = unsafe { std::slice::from_raw_parts(data, length as usize) };
    let item = if bytes.len() > l.max_sysex.max(3) {
        Inbound::Error { source: l.source.clone(), code: ErrorCode::SysexTooLarge }
    } else {
        match Message::new(bytes) {
            Some(m) => Inbound::Message(MidiEvent::new(l.source.clone(), m)),
            None => Inbound::Error { source: l.source.clone(), code: ErrorCode::MidiMessageInvalid },
        }
    };
    (l.sink)(item);
}

/// The live driver handle; `None` once the port is withdrawn.
struct Handle(Port);
// SAFETY: the driver handle may be used from any thread; access is serialised.
unsafe impl Send for Handle {}

struct Published {
    name: String,
    handle: Arc<Mutex<Option<Handle>>>,
    context: Arc<Context>,
    api: Api,
}

impl Drop for Published {
    fn drop(&mut self) {
        // Take the handle first so senders fail cleanly, then close unlocked.
        let handle = self.handle.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(h) = handle {
            // SAFETY: closes a port we created exactly once.
            unsafe { (self.api.close)(h.0) };
        }
        *self.context.listener.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

pub struct TeVirtualMidi {
    api: Option<Api>,
    ports: HashMap<String, Published>,
}

impl Default for TeVirtualMidi {
    fn default() -> Self {
        Self::new()
    }
}

impl TeVirtualMidi {
    pub fn new() -> Self {
        TeVirtualMidi { api: Api::load(), ports: HashMap::new() }
    }
    pub fn available(&self) -> bool {
        self.api.is_some()
    }
    fn port_of(&self, id: &str, suffix: &str) -> Result<&Published> {
        id.strip_prefix("virtual:")
            .and_then(|s| s.strip_suffix(suffix))
            .and_then(|p| self.ports.get(p))
            .ok_or_else(|| MidiError::new(ErrorCode::EndpointNotFound, "virtual port is not published").endpoint(id))
    }
}

struct Input(Arc<Context>);
impl InputConnection for Input {}
impl Drop for Input {
    fn drop(&mut self) {
        *self.0.listener.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

struct Output {
    handle: Arc<Mutex<Option<Handle>>>,
    send: SendData,
    id: String,
}
impl OutputConnection for Output {
    fn send(&mut self, message: &Message) -> Result<()> {
        let guard = self.handle.lock().unwrap_or_else(|e| e.into_inner());
        let bytes = message.bytes();
        // SAFETY: the handle is open while the guard holds it.
        let ok = guard.as_ref().is_some_and(|h| unsafe { (self.send)(h.0, bytes.as_ptr(), bytes.len() as u32) } != 0);
        if ok {
            Ok(())
        } else {
            Err(MidiError::new(ErrorCode::OutputSendFailed, "the virtual port rejected the message").endpoint(&self.id))
        }
    }
}

impl MidiBackend for TeVirtualMidi {
    fn id(&self) -> &'static str {
        "virtual"
    }
    fn status(&self) -> BackendStatus {
        let ready = self.api.is_some();
        BackendStatus {
            id: "virtual".into(),
            name: "teVirtualMIDI provider (licence-gated, local evaluation)".into(),
            state: if ready { "ready" } else { "notInstalled" }.into(),
            detail: if ready {
                "Uses the separately installed teVirtualMIDI driver by Tobias Erichsen. Ports exist while MIDI Hub runs. This build may not be distributed without the vendor's clearance. Driver signature is not checked by MIDI Hub."
            } else {
                "teVirtualMIDI.dll was not found. Install the vendor's software (for example loopMIDI)."
            }
            .into(),
            version: self.api.and_then(|a| a.version()),
            capabilities: ready.then_some(Capabilities {
                midi1_io: true,
                enumeration: true,
                virtual_create_remove: true,
                multi_client: true,
                endpoint_mute: true,
                stable_identity: true,
                max_sysex_bytes: MAX_SYSEX,
                ..Default::default()
            }),
        }
    }
    fn enumerate(&mut self) -> Result<Vec<Endpoint>> {
        let mut ids: Vec<_> = self.ports.iter().collect();
        ids.sort_by(|a, b| a.1.name.cmp(&b.1.name));
        Ok(ids
            .into_iter()
            .flat_map(|(id, p)| {
                [("in", Direction::Source), ("out", Direction::Destination)].map(|(suffix, direction)| Endpoint {
                    id: format!("virtual:{id}:{suffix}"),
                    name: p.name.clone(),
                    backend: "virtual".into(),
                    direction,
                    kind: EndpointKind::Virtual,
                    ambiguous: false,
                })
            })
            .collect())
    }
    fn open_input(&mut self, id: &str, options: InputOptions, sink: EventSink) -> Result<Box<dyn InputConnection>> {
        let context = self.port_of(id, ":in")?.context.clone();
        *context.listener.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(Listener { source: id.into(), max_sysex: options.max_sysex, sink });
        Ok(Box::new(Input(context)))
    }
    fn open_output(&mut self, id: &str) -> Result<Box<dyn OutputConnection>> {
        let port = self.port_of(id, ":out")?;
        Ok(Box::new(Output { handle: port.handle.clone(), send: port.api.send, id: id.into() }))
    }
    fn virtual_provider(&mut self) -> Option<&mut dyn VirtualEndpointProvider> {
        if self.api.is_some() {
            Some(self)
        } else {
            None
        }
    }
}

impl VirtualEndpointProvider for TeVirtualMidi {
    fn create_port(&mut self, port_id: &str, name: &str) -> Result<()> {
        let api = self.api.ok_or_else(|| MidiError::new(ErrorCode::VirtualProviderNotInstalled, "driver not found"))?;
        let context = Arc::new(Context::default());
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: the context outlives the port (held by Published).
        let handle = unsafe {
            (api.create)(wide.as_ptr(), Some(received), Arc::as_ptr(&context) as usize, MAX_SYSEX, FLAG_PARSE_RX | FLAG_PARSE_TX)
        };
        if handle.is_null() {
            let os = std::io::Error::last_os_error();
            return Err(MidiError::new(ErrorCode::EndpointCreateFailed, format!("driver could not create \"{name}\": {os}")));
        }
        let published = Published { name: name.into(), handle: Arc::new(Mutex::new(Some(Handle(handle)))), context, api };
        self.ports.insert(port_id.into(), published);
        Ok(())
    }
    fn remove_port(&mut self, port_id: &str) -> Result<()> {
        self.ports.remove(port_id).map(drop).ok_or_else(|| MidiError::new(ErrorCode::EndpointNotFound, "no such virtual port"))
    }
    fn ports(&self) -> Vec<(String, String)> {
        self.ports.iter().map(|(id, p)| (id.clone(), p.name.clone())).collect()
    }
}
