//! Legacy MIDI 1.0 backend (WinMM) with callback input, SysEx buffers and
//! device-interface change notifications. WinMM cannot create virtual ports.
//!
//! Safety invariants for input sessions:
//! * `InputShared` outlives the device handle: it is freed only after
//!   `midiInClose` returns, after which WinMM makes no further callbacks.
//! * The callback never calls a multimedia function; it hands used buffers to a
//!   helper thread that re-queues them.
//! * Buffers are unprepared only after `midiInReset` has returned them and the
//!   helper thread has stopped.
use super::*;
use crate::core::parser::{Parsed, StreamParser};
use crate::core::{fnv1a, Capabilities, Direction, EndpointKind, MidiError};
use crossbeam_channel::{bounded, Receiver, Sender};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
use windows_sys::Win32::Devices::Properties::DEVPKEY_DeviceInterface_Enabled;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Media::Audio::*;
use windows_sys::Win32::System::Threading::{CreateEventW, ResetEvent, WaitForSingleObject};

const SYSEX_BUFFERS: usize = 4;
const SYSEX_BUFFER_LEN: usize = 4096;
const SYSEX_TIMEOUT: Duration = Duration::from_secs(5);
const MM_OK: u32 = 0;
const MMSYSERR_ALLOCATED: u32 = 4;
const CALLBACK_EVENT_FLAG: u32 = 0x0005_0000;
const CALLBACK_FUNCTION_FLAG: u32 = 0x0003_0000;
const DONE: u32 = 0x0000_0001;
const MIM_DATA_MSG: u32 = 0x3C3;
const MIM_LONGDATA_MSG: u32 = 0x3C4;
const MIM_ERROR_MSG: u32 = 0x3C5;
const MIM_LONGERROR_MSG: u32 = 0x3C6;
const DRV_QUERYDEVICEINTERFACE: u32 = 0x080C;
const DRV_QUERYDEVICEINTERFACESIZE: u32 = 0x080D;

fn text(raw: &[u16]) -> String {
    let end = raw.iter().position(|c| *c == 0).unwrap_or(raw.len());
    String::from_utf16_lossy(&raw[..end])
}

#[derive(Clone)]
struct Raw {
    direction: Direction,
    name: String,
    fingerprint: u64,
    /// WinMM's current index for this direction. Never persisted.
    device: u32,
}

/// Stable identity: name, manufacturer, product and (when the driver reports
/// it) the device interface path. Array indices are never persisted.
fn assign_ids(raws: &[Raw]) -> Vec<(Endpoint, u32)> {
    let mut totals: HashMap<(bool, u64), u32> = HashMap::new();
    for r in raws {
        *totals.entry((r.direction == Direction::Source, r.fingerprint)).or_default() += 1;
    }
    let mut seen: HashMap<(bool, u64), u32> = HashMap::new();
    raws.iter()
        .map(|r| {
            let source = r.direction == Direction::Source;
            let key = (source, r.fingerprint);
            let ordinal = seen.entry(key).or_default();
            let suffix = if *ordinal == 0 { String::new() } else { format!("~{ordinal}") };
            *ordinal += 1;
            let id = format!("winmm:{}:{:016x}{suffix}", if source { "in" } else { "out" }, r.fingerprint);
            let e = Endpoint {
                id,
                name: r.name.clone(),
                backend: "winmm".into(),
                direction: r.direction,
                kind: EndpointKind::System,
                ambiguous: totals[&key] > 1,
            };
            (e, r.device)
        })
        .collect()
}

fn interface_path(query: impl Fn(u32, usize, usize) -> u32) -> String {
    let mut bytes: u32 = 0;
    if query(DRV_QUERYDEVICEINTERFACESIZE, &mut bytes as *mut u32 as usize, 0) != MM_OK || bytes == 0 || bytes > 4096 {
        return String::new();
    }
    let mut buf = vec![0u16; (bytes as usize).div_ceil(2)];
    if query(DRV_QUERYDEVICEINTERFACE, buf.as_mut_ptr() as usize, bytes as usize) != MM_OK {
        return String::new();
    }
    text(&buf).to_lowercase()
}

/// Windows can keep a removed device in a running program's WinMM list, so ask
/// the device manager whether the interface behind a port still exists. An
/// unknown answer counts as present.
fn is_present(interface: &str) -> bool {
    if interface.is_empty() {
        return true;
    }
    let path: Vec<u16> = interface.encode_utf16().chain([0]).collect();
    let (mut kind, mut value, mut size) = (0, 0u8, 1u32);
    // SAFETY: a terminated path and a one byte buffer for a boolean property.
    let result = unsafe {
        CM_Get_Device_Interface_PropertyW(path.as_ptr(), &DEVPKEY_DeviceInterface_Enabled, &mut kind, &mut value, &mut size, 0)
    };
    match result {
        CR_SUCCESS => value != 0,
        CR_NO_SUCH_DEVICE_INTERFACE => false,
        _ => true,
    }
}

fn fingerprint(name: &str, mid: u16, pid: u16, path: &str) -> u64 {
    // Software (root enumerated) drivers number their instances in creation
    // order, so that path says nothing about which port this is.
    let path = if path.starts_with(r"\\?\root#") { "" } else { path };
    fnv1a(format!("{name}\u{1}{mid}\u{1}{pid}\u{1}{path}").as_bytes())
}

fn scan() -> Vec<Raw> {
    let mut out = vec![];
    // SAFETY: plain enumeration calls with correctly sized output structures.
    unsafe {
        for i in 0..midiInGetNumDevs() {
            let mut caps: MIDIINCAPSW = std::mem::zeroed();
            if midiInGetDevCapsW(i as usize, &mut caps, std::mem::size_of::<MIDIINCAPSW>() as u32) != MM_OK {
                continue;
            }
            let name = text(&{ caps.szPname });
            let path = interface_path(|m, a, b| midiInMessage(i as usize as HMIDIIN, m, a, b));
            if !is_present(&path) {
                continue;
            }
            out.push(Raw {
                device: i,
                direction: Direction::Source,
                fingerprint: fingerprint(&name, caps.wMid, caps.wPid, &path),
                name,
            });
        }
        for i in 0..midiOutGetNumDevs() {
            let mut caps: MIDIOUTCAPSW = std::mem::zeroed();
            if midiOutGetDevCapsW(i as usize, &mut caps, std::mem::size_of::<MIDIOUTCAPSW>() as u32) != MM_OK {
                continue;
            }
            let name = text(&{ caps.szPname });
            let path = interface_path(|m, a, b| midiOutMessage(i as usize as HMIDIOUT, m, a, b));
            if !is_present(&path) {
                continue;
            }
            out.push(Raw {
                device: i,
                direction: Direction::Destination,
                fingerprint: fingerprint(&name, caps.wMid, caps.wPid, &path),
                name,
            });
        }
    }
    out
}

fn open_error(code: u32, input: bool, id: &str) -> MidiError {
    let mut buf = [0u16; 256];
    // SAFETY: buffer length is passed correctly.
    unsafe {
        if input {
            midiInGetErrorTextW(code, buf.as_mut_ptr(), buf.len() as u32);
        } else {
            midiOutGetErrorTextW(code, buf.as_mut_ptr(), buf.len() as u32);
        }
    }
    let kind = match code {
        MMSYSERR_ALLOCATED => ErrorCode::DeviceBusy,
        _ if input => ErrorCode::InputOpenFailed,
        _ => ErrorCode::OutputOpenFailed,
    };
    MidiError::new(kind, format!("Windows error {code}: {}", text(&buf))).endpoint(id)
}

#[derive(Default)]
pub struct WinMmBackend {
    watch: Option<Watch>,
}

impl WinMmBackend {
    pub fn new() -> Self {
        Self::default()
    }
    fn find(&self, id: &str, direction: Direction) -> Result<u32> {
        assign_ids(&scan())
            .into_iter()
            .find(|(e, _)| e.id == id && e.direction == direction)
            .map(|(_, i)| i)
            .ok_or_else(|| MidiError::new(ErrorCode::EndpointNotFound, "device is not present").endpoint(id))
    }
}

impl MidiBackend for WinMmBackend {
    fn id(&self) -> &'static str {
        "winmm"
    }
    fn status(&self) -> BackendStatus {
        BackendStatus {
            id: "winmm".into(),
            name: "Legacy MIDI 1.0 (WinMM)".into(),
            state: "ready".into(),
            detail: "Opens existing devices. Whether several applications can share one device depends on its driver. WinMM cannot create virtual ports.".into(),
            version: None,
            capabilities: Some(Capabilities {
                midi1_io: true,
                midi2_ump: false,
                enumeration: true,
                virtual_create_remove: false,
                persistent_endpoints: false,
                multi_client: false,
                endpoint_mute: false,
                stable_identity: true,
                max_sysex_bytes: 1 << 20,
                timestamps: false,
                hotplug_notifications: self.watch.is_some(),
            }),
        }
    }
    fn enumerate(&mut self) -> Result<Vec<Endpoint>> {
        Ok(assign_ids(&scan()).into_iter().map(|(e, _)| e).collect())
    }
    fn open_input(&mut self, id: &str, options: InputOptions, sink: EventSink) -> Result<Box<dyn InputConnection>> {
        let device = self.find(id, Direction::Source)?;
        Ok(Box::new(Input::open(device, id, options, sink)?))
    }
    fn open_output(&mut self, id: &str) -> Result<Box<dyn OutputConnection>> {
        let device = self.find(id, Direction::Destination)?;
        Ok(Box::new(Output::open(device, id)?))
    }
    fn watch(&mut self, on_change: ChangeSink) -> bool {
        self.watch = Watch::new(on_change);
        self.watch.is_some()
    }
}

// ---------------------------------------------------------------- input ----

struct InputShared {
    source: String,
    sink: EventSink,
    closing: AtomicBool,
    parser: Mutex<(StreamParser, Instant)>,
    requeue: Sender<usize>,
}

struct Buffer {
    header: MIDIHDR,
    data: [u8; SYSEX_BUFFER_LEN],
}

/// Raw pointers handed to the re-queue thread.
struct Requeue {
    handle: HMIDIIN,
    buffers: Vec<*mut Buffer>,
    rx: Receiver<usize>,
}
// SAFETY: the pointers stay valid until the thread is joined (see module docs).
unsafe impl Send for Requeue {}

impl Requeue {
    fn run(self) {
        while let Ok(i) = self.rx.recv() {
            if i == usize::MAX {
                break;
            }
            // SAFETY: the driver returned this buffer, so we may queue it again.
            unsafe {
                let b = self.buffers[i];
                (*b).header.dwBytesRecorded = 0;
                midiInAddBuffer(self.handle, &mut (*b).header, std::mem::size_of::<MIDIHDR>() as u32);
            }
        }
    }
}

// SAFETY: registered only with midiInOpen, which passes the instance pointer
// given there and, for long messages, a header of one of our buffers.
unsafe extern "system" fn input_callback(_handle: HMIDIIN, message: u32, instance: usize, param1: usize, _param2: usize) {
    // SAFETY: instance is the InputShared pointer registered at open.
    let shared = unsafe { &*(instance as *const InputShared) };
    match message {
        MIM_DATA_MSG => {
            if shared.closing.load(Ordering::Acquire) {
                return;
            }
            let raw = (param1 as u32).to_le_bytes();
            let len = crate::core::message::expected_len(raw[0]).unwrap_or(0);
            match Message::new(&raw[..len]) {
                Some(m) => (shared.sink)(Inbound::Message(MidiEvent::new(shared.source.clone(), m))),
                None => (shared.sink)(Inbound::Error { source: shared.source.clone(), code: ErrorCode::MidiMessageInvalid }),
            }
        }
        MIM_LONGDATA_MSG | MIM_LONGERROR_MSG => {
            // During reset the buffers come back; they must not be re-queued.
            if shared.closing.load(Ordering::Acquire) {
                return;
            }
            // SAFETY: param1 points at the MIDIHDR embedded at the start of one
            // of our Buffers, which the driver has finished writing.
            let header = unsafe { &*(param1 as *const MIDIHDR) };
            let mut parsed = vec![];
            {
                let mut p = shared.parser.lock().unwrap_or_else(|e| e.into_inner());
                if p.0.in_sysex() && p.1.elapsed() > SYSEX_TIMEOUT {
                    if let Some(code) = p.0.abort() {
                        parsed.push(Parsed::Error(code));
                    }
                }
                p.1 = Instant::now();
                if message == MIM_LONGERROR_MSG {
                    if let Some(code) = p.0.abort() {
                        parsed.push(Parsed::Error(code));
                    }
                } else {
                    let len = (header.dwBytesRecorded as usize).min(SYSEX_BUFFER_LEN);
                    // SAFETY: lpData points at the buffer's data array.
                    let data = unsafe { std::slice::from_raw_parts(header.lpData as *const u8, len) };
                    p.0.push(data, &mut parsed);
                }
            }
            for item in parsed {
                (shared.sink)(match item {
                    Parsed::Message(m) => Inbound::Message(MidiEvent::new(shared.source.clone(), m)),
                    Parsed::Error(code) => Inbound::Error { source: shared.source.clone(), code },
                });
            }
            let _ = shared.requeue.try_send(header.dwUser);
        }
        MIM_ERROR_MSG => (shared.sink)(Inbound::Error { source: shared.source.clone(), code: ErrorCode::MidiMessageInvalid }),
        _ => {}
    }
}

struct Input {
    handle: HMIDIIN,
    shared: *mut InputShared,
    buffers: Vec<*mut Buffer>,
    worker: Option<std::thread::JoinHandle<()>>,
}
// SAFETY: the handle and pointers are owned exclusively by this value.
unsafe impl Send for Input {}
impl InputConnection for Input {}

impl Input {
    fn open(device: u32, id: &str, options: InputOptions, sink: EventSink) -> Result<Input> {
        let (tx, rx) = bounded(SYSEX_BUFFERS + 1);
        let shared = Box::into_raw(Box::new(InputShared {
            source: id.to_string(),
            sink,
            closing: AtomicBool::new(false),
            parser: Mutex::new((StreamParser::new(options.max_sysex), Instant::now())),
            requeue: tx,
        }));
        let mut handle: HMIDIIN = std::ptr::null_mut();
        // SAFETY: shared stays alive until Drop closes the handle.
        let code = unsafe {
            midiInOpen(&mut handle, device, input_callback as *const () as usize, shared as usize, CALLBACK_FUNCTION_FLAG)
        };
        if code != MM_OK {
            // SAFETY: open failed, so no callback will use it.
            drop(unsafe { Box::from_raw(shared) });
            return Err(open_error(code, true, id));
        }
        let mut input = Input { handle, shared, buffers: vec![], worker: None };
        let size = std::mem::size_of::<MIDIHDR>() as u32;
        for i in 0..SYSEX_BUFFERS {
            // SAFETY: a zeroed header and byte array are valid initial values.
            let b: *mut Buffer = Box::into_raw(Box::new(unsafe { std::mem::zeroed::<Buffer>() }));
            // SAFETY: b is a live allocation that is not moved while prepared.
            unsafe {
                (*b).header.lpData = (*b).data.as_mut_ptr();
                (*b).header.dwBufferLength = SYSEX_BUFFER_LEN as u32;
                (*b).header.dwUser = i;
                if midiInPrepareHeader(handle, &mut (*b).header, size) != MM_OK
                    || midiInAddBuffer(handle, &mut (*b).header, size) != MM_OK
                {
                    input.buffers.push(b);
                    return Err(MidiError::new(ErrorCode::InputOpenFailed, "could not prepare SysEx buffers").endpoint(id));
                }
            }
            input.buffers.push(b);
        }
        let requeue = Requeue { handle, buffers: input.buffers.clone(), rx };
        input.worker = std::thread::Builder::new().name("midi-in-requeue".into()).spawn(move || requeue.run()).ok();
        // SAFETY: handle is open.
        let code = unsafe { midiInStart(handle) };
        if code != MM_OK {
            return Err(open_error(code, true, id));
        }
        Ok(input)
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        let size = std::mem::size_of::<MIDIHDR>() as u32;
        // SAFETY: shutdown order: stop callbacks, stop the helper, return and
        // unprepare buffers, close the handle, then free memory.
        unsafe {
            (*self.shared).closing.store(true, Ordering::Release);
            midiInStop(self.handle);
            if let Some(w) = self.worker.take() {
                let _ = (*self.shared).requeue.send(usize::MAX);
                let _ = w.join();
            }
            midiInReset(self.handle);
            for &b in &self.buffers {
                midiInUnprepareHeader(self.handle, &mut (*b).header, size);
            }
            if midiInClose(self.handle) == MM_OK {
                for b in self.buffers.drain(..) {
                    drop(Box::from_raw(b));
                }
                drop(Box::from_raw(self.shared));
            }
            // If close failed the driver may still hold the memory: leak it.
        }
    }
}

// --------------------------------------------------------------- output ----

struct Output {
    handle: HMIDIOUT,
    event: HANDLE,
    id: String,
}
// SAFETY: used by one thread at a time (the output worker that owns it).
unsafe impl Send for Output {}

impl Output {
    fn open(device: u32, id: &str) -> Result<Output> {
        // SAFETY: creates an unnamed manual-reset event.
        let event = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        if event.is_null() {
            return Err(MidiError::new(ErrorCode::OutputOpenFailed, "could not create an event").endpoint(id));
        }
        let mut handle: HMIDIOUT = std::ptr::null_mut();
        // SAFETY: the event handle outlives the device handle.
        let code = unsafe { midiOutOpen(&mut handle, device, event as usize, 0, CALLBACK_EVENT_FLAG) };
        if code != MM_OK {
            // SAFETY: closing the event we created.
            unsafe { CloseHandle(event) };
            return Err(open_error(code, false, id));
        }
        Ok(Output { handle, event, id: id.into() })
    }

    fn failed(&self, code: u32) -> MidiError {
        MidiError::new(ErrorCode::OutputSendFailed, format!("Windows error {code} while sending")).endpoint(&self.id)
    }

    fn send_long(&mut self, bytes: &[u8]) -> Result<()> {
        let mut data = bytes.to_vec();
        let size = std::mem::size_of::<MIDIHDR>() as u32;
        // SAFETY: the header and data stay alive until the driver marks the
        // buffer done (or reset returns it) and it is unprepared.
        unsafe {
            let mut header: Box<MIDIHDR> = Box::new(std::mem::zeroed());
            header.lpData = data.as_mut_ptr();
            header.dwBufferLength = data.len() as u32;
            header.dwBytesRecorded = data.len() as u32;
            let code = midiOutPrepareHeader(self.handle, &mut *header, size);
            if code != MM_OK {
                return Err(self.failed(code));
            }
            ResetEvent(self.event);
            let code = midiOutLongMsg(self.handle, &*header, size);
            if code != MM_OK {
                midiOutUnprepareHeader(self.handle, &mut *header, size);
                return Err(self.failed(code));
            }
            // 3125 bytes/s on a DIN cable, plus a generous margin.
            let deadline = Instant::now() + Duration::from_millis(2000 + data.len() as u64 / 2);
            while std::ptr::read_volatile(std::ptr::addr_of!(header.dwFlags)) & DONE == 0 {
                if Instant::now() > deadline {
                    midiOutReset(self.handle);
                    break;
                }
                WaitForSingleObject(self.event, 20);
                ResetEvent(self.event);
            }
            let timed_out = Instant::now() > deadline;
            if midiOutUnprepareHeader(self.handle, &mut *header, size) != MM_OK {
                // Still owned by the driver: leak rather than free.
                std::mem::forget(header);
                std::mem::forget(data);
                return Err(self.failed(65));
            }
            if timed_out {
                return Err(MidiError::new(ErrorCode::OutputSendFailed, "SysEx send timed out").endpoint(&self.id));
            }
        }
        Ok(())
    }
}

impl OutputConnection for Output {
    fn send(&mut self, message: &Message) -> Result<()> {
        let b = message.bytes();
        if b[0] == 0xF0 {
            return self.send_long(b);
        }
        let mut packed = [0u8; 4];
        packed[..b.len()].copy_from_slice(b);
        // SAFETY: handle is open.
        let code = unsafe { midiOutShortMsg(self.handle, u32::from_le_bytes(packed)) };
        if code != MM_OK {
            return Err(self.failed(code));
        }
        Ok(())
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        // SAFETY: closing handles we own. No midiOutReset here: it would send
        // note-offs on every channel, which cleanup already handles precisely.
        unsafe {
            midiOutClose(self.handle);
            CloseHandle(self.event);
        }
    }
}

// --------------------------------------------------------- notifications ----

struct Watch {
    notify: HCMNOTIFICATION,
    ctx: *mut ChangeSink,
}
// SAFETY: only used to unregister on drop.
unsafe impl Send for Watch {}

unsafe extern "system" fn device_changed(
    _: HCMNOTIFICATION,
    context: *const c_void,
    _action: CM_NOTIFY_ACTION,
    _data: *const CM_NOTIFY_EVENT_DATA,
    _size: u32,
) -> u32 {
    // SAFETY: context is the boxed sink, alive until unregistration.
    let sink = unsafe { &*(context as *const ChangeSink) };
    sink();
    0
}

impl Watch {
    fn new(sink: ChangeSink) -> Option<Watch> {
        let ctx = Box::into_raw(Box::new(sink));
        let mut notify: HCMNOTIFICATION = Default::default();
        // SAFETY: the filter is initialised as documented; ctx outlives it.
        unsafe {
            let mut filter: CM_NOTIFY_FILTER = std::mem::zeroed();
            filter.cbSize = std::mem::size_of::<CM_NOTIFY_FILTER>() as u32;
            filter.Flags = CM_NOTIFY_FILTER_FLAG_ALL_INTERFACE_CLASSES;
            filter.FilterType = CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE;
            if CM_Register_Notification(&filter, ctx as *const c_void, Some(device_changed), &mut notify) != CR_SUCCESS {
                drop(Box::from_raw(ctx));
                return None;
            }
        }
        Some(Watch { notify, ctx })
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: unregistering waits for running callbacks to finish.
        unsafe {
            CM_Unregister_Notification(self.notify);
            drop(Box::from_raw(self.ctx));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(direction: Direction, name: &str, path: &str) -> Raw {
        Raw { direction, name: name.into(), fingerprint: fingerprint(name, 1, 2, path), device: 0 }
    }

    #[test]
    fn ids_do_not_depend_on_enumeration_order() {
        // The index WinMM reported travels with the device, even when absent
        // devices before it were skipped.
        let a = Raw { device: 0, ..raw(Direction::Source, "Keys", "usb#a") };
        let b = Raw { device: 3, ..raw(Direction::Source, "Pad", "usb#b") };
        let first = assign_ids(&[a.clone(), b.clone()]);
        let second = assign_ids(&[b, a]);
        assert_eq!(first[0].0.id, second[1].0.id);
        assert_eq!((first[0].1, first[1].1, second[0].1), (0, 3, 3));
        assert!(!first[0].0.ambiguous);
    }

    #[test]
    fn unknown_or_missing_interfaces() {
        assert!(is_present(""), "no path reported: assume present");
        assert!(!is_present("\\\\?\\root#media#9999#{6dc23320-ab33-4ce4-80d4-bbb3ebbf2814}\\no-such-device"));
    }

    #[test]
    fn software_ports_keep_their_identity_when_the_instance_path_changes() {
        let root = |n: u32| format!(r"\\?\root#media#000{n}#{{guid}}\port{n}");
        assert_eq!(fingerprint("Loop", 1, 2, &root(0)), fingerprint("Loop", 1, 2, &root(7)));
        assert_ne!(fingerprint("Loop", 1, 2, &root(0)), fingerprint("Other", 1, 2, &root(0)));
        let usb = |n: u32| format!(r"\\?\usb#vid_1&pid_2#{n}#{{guid}}");
        assert_ne!(fingerprint("Keys", 1, 2, &usb(1)), fingerprint("Keys", 1, 2, &usb(2)));
    }

    #[test]
    fn indistinguishable_devices_are_marked_ambiguous() {
        let a = raw(Direction::Source, "Keys", "");
        let ids = assign_ids(&[a.clone(), a, raw(Direction::Destination, "Keys", "")]);
        assert!(ids[0].0.ambiguous && ids[1].0.ambiguous && !ids[2].0.ambiguous);
        assert_ne!(ids[0].0.id, ids[1].0.id);
        assert!(ids[2].0.id.starts_with("winmm:out:"));
    }

    #[test]
    fn real_enumeration_succeeds() {
        let list = WinMmBackend::new().enumerate().unwrap();
        for e in &list {
            println!("{:?} {} {}", e.direction, e.name, e.id);
        }
        let mut ids: Vec<_> = list.iter().map(|e| &e.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), list.len());
    }
}
