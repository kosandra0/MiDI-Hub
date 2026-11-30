//! Windows version, Windows MIDI Services capability state and power events.
use crate::core::BackendStatus;
use serde::Serialize;
use std::ffi::c_void;
use std::sync::Arc;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Power::{
    PowerRegisterSuspendResumeNotification, PowerUnregisterSuspendResumeNotification, DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS,
};

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct OsInfo {
    pub name: String,
    pub major: u32,
    pub minor: u32,
    pub build: u32,
    pub display_version: String,
    pub arch: String,
    pub process_x64: bool,
}

#[repr(C)]
struct OsVersionInfoW {
    size: u32,
    major: u32,
    minor: u32,
    build: u32,
    platform: u32,
    csd: [u16; 128],
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn rtl_version() -> Option<(u32, u32, u32)> {
    // SAFETY: ntdll is always loaded; RtlGetVersion fills a correctly sized struct.
    unsafe {
        let ntdll = GetModuleHandleW(wide("ntdll.dll").as_ptr());
        if ntdll.is_null() {
            return None;
        }
        let f = GetProcAddress(ntdll, c"RtlGetVersion".as_ptr().cast())?;
        // SAFETY: this is the documented signature of RtlGetVersion.
        let f: unsafe extern "system" fn(*mut OsVersionInfoW) -> i32 = std::mem::transmute(f);
        let mut info: OsVersionInfoW = std::mem::zeroed();
        info.size = std::mem::size_of::<OsVersionInfoW>() as u32;
        (f(&mut info) == 0).then_some((info.major, info.minor, info.build))
    }
}

pub fn os_info() -> OsInfo {
    let (major, minor, build) = rtl_version().unwrap_or_default();
    let name = if major == 10 && build >= 22000 {
        "Windows 11"
    } else if major == 10 {
        "Windows 10"
    } else {
        "Windows"
    };
    let display_version = match build {
        19045 => "22H2",
        22000 => "21H2",
        22621 => "22H2",
        22631 => "23H2",
        26100 => "24H2",
        26200 => "25H2",
        _ => "",
    };
    OsInfo {
        name: name.into(),
        major,
        minor,
        build,
        display_version: display_version.into(),
        arch: std::env::var("PROCESSOR_ARCHITECTURE").unwrap_or_else(|_| std::env::consts::ARCH.into()),
        process_x64: cfg!(target_arch = "x86_64"),
    }
}

/// First build with the in-box `Windows.Devices.Midi2` API (Windows 11 25H2).
pub const MIDI2_MIN_BUILD: u32 = 26200;

/// The modern API is detected only. No adapter ships in this version, so it is
/// never reported as ready.
pub fn windows_midi_services_status(build: u32) -> BackendStatus {
    let (state, detail) = if build < MIDI2_MIN_BUILD {
        (
            "unsupportedOs",
            format!("Windows.Devices.Midi2 needs Windows 11 25H2 (build {MIDI2_MIN_BUILD}) or later; this PC is build {build}."),
        )
    } else {
        (
            "notImplemented",
            "This Windows build may provide Windows MIDI Services, but MIDI Hub 1.0 has no adapter for it yet. The Legacy MIDI 1.0 path is used.".to_string(),
        )
    };
    BackendStatus {
        id: "wms".into(),
        name: "Windows MIDI Services".into(),
        state: state.into(),
        detail,
        version: None,
        capabilities: None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PowerEvent {
    Suspend,
    Resume,
}
type PowerSink = Arc<dyn Fn(PowerEvent) + Send + Sync>;

/// Suspend/resume subscription; dropping it unregisters.
pub struct PowerWatch {
    handle: *mut c_void,
    ctx: *mut PowerSink,
    _params: Box<DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS>,
}
// SAFETY: the raw pointers are only used for unregistration on drop.
unsafe impl Send for PowerWatch {}
unsafe impl Sync for PowerWatch {}

unsafe extern "system" fn power_callback(context: *const c_void, kind: u32, _setting: *const c_void) -> u32 {
    const PBT_APMSUSPEND: u32 = 4;
    const PBT_APMRESUMEAUTOMATIC: u32 = 18;
    // SAFETY: context is the boxed sink, alive until unregistration.
    let sink = unsafe { &*(context as *const PowerSink) };
    match kind {
        PBT_APMSUSPEND => sink(PowerEvent::Suspend),
        PBT_APMRESUMEAUTOMATIC => sink(PowerEvent::Resume),
        _ => {}
    }
    0
}

impl PowerWatch {
    pub fn new(sink: PowerSink) -> Option<PowerWatch> {
        const DEVICE_NOTIFY_CALLBACK: u32 = 2;
        let ctx = Box::into_raw(Box::new(sink));
        let params = Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS { Callback: Some(power_callback), Context: ctx.cast() });
        let mut handle: *mut c_void = std::ptr::null_mut();
        // SAFETY: params and ctx outlive the registration (owned by PowerWatch).
        let result = unsafe {
            PowerRegisterSuspendResumeNotification(
                DEVICE_NOTIFY_CALLBACK,
                (&*params as *const DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS) as *mut c_void,
                &mut handle,
            )
        };
        if result != 0 {
            // SAFETY: registration failed, so nothing else holds ctx.
            drop(unsafe { Box::from_raw(ctx) });
            return None;
        }
        Some(PowerWatch { handle, ctx, _params: params })
    }
}

impl Drop for PowerWatch {
    fn drop(&mut self) {
        // SAFETY: after unregistration no callback can run, so ctx can be freed.
        unsafe {
            PowerUnregisterSuspendResumeNotification(self.handle as _);
            drop(Box::from_raw(self.ctx));
        }
    }
}
