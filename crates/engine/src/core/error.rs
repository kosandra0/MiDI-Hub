use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    BackendUnavailable,
    BackendApiUnsupported,
    MidiServiceUnavailable,
    VirtualProviderNotInstalled,
    VirtualProviderLicenseRequired,
    DriverInstallRequiresAdmin,
    DriverSignatureInvalid,
    EndpointCreateFailed,
    EndpointNameConflict,
    EndpointNotFound,
    DeviceBusy,
    DeviceDisconnected,
    InputOpenFailed,
    OutputOpenFailed,
    OutputSendFailed,
    RouteCycleWarning,
    RouteInvalid,
    FeedbackCircuitBreaker,
    QueueOverflow,
    MidiMessageInvalid,
    SysexTooLarge,
    SysexIncomplete,
    ConfigInvalid,
    ConfigMigrationFailed,
    ConfigWriteFailed,
    ProfileImportRejected,
    MidiExportFailed,
    IpcUnavailable,
    EngineShutdownTimeout,
}

impl ErrorCode {
    /// (likely cause, safe next step, whether a retry is meaningful)
    pub fn guidance(self) -> (&'static str, &'static str, bool) {
        use ErrorCode::*;
        match self {
            BackendUnavailable => ("The MIDI backend could not be initialised.", "Run diagnostics, then restart MIDI Hub.", true),
            BackendApiUnsupported => {
                ("This Windows build does not provide the requested API.", "Use the Legacy MIDI 1.0 backend.", false)
            }
            MidiServiceUnavailable => {
                ("The Windows MIDI service is not running.", "Check Windows services, then run diagnostics.", true)
            }
            VirtualProviderNotInstalled => (
                "No virtual MIDI provider is available in this build or on this PC.",
                "Create ports with a separately installed loopback tool; they appear as ordinary devices.",
                false,
            ),
            VirtualProviderLicenseRequired => {
                ("The provider is not licensed for this build.", "Use a build that includes a cleared provider.", false)
            }
            DriverInstallRequiresAdmin => {
                ("Installing a driver needs administrator rights.", "Run the vendor's signed installer.", false)
            }
            DriverSignatureInvalid => {
                ("The driver signature could not be verified.", "Do not install it; obtain it from the vendor.", false)
            }
            EndpointCreateFailed => {
                ("The provider refused to create the port.", "Try another name and check the provider.", true)
            }
            EndpointNameConflict => {
                ("A port with this name already exists or the name is not allowed.", "Choose a different name.", false)
            }
            EndpointNotFound => ("The device is not currently present.", "Reconnect it or choose a replacement.", true),
            DeviceBusy => ("Another application holds the device.", "Close that application, then retry.", true),
            DeviceDisconnected => ("The device was removed.", "Reconnect it; routes resume automatically.", true),
            InputOpenFailed => ("Windows could not open the input.", "Close other applications using it, then retry.", true),
            OutputOpenFailed => ("Windows could not open the output.", "Close other applications using it, then retry.", true),
            OutputSendFailed => ("Windows rejected a message for this output.", "Check the device connection.", true),
            RouteCycleWarning => {
                ("This route would take part in a loop.", "Review the path and acknowledge the loop only if intended.", false)
            }
            RouteInvalid => ("The route settings are not valid.", "Correct the reported values.", false),
            FeedbackCircuitBreaker => (
                "A message flood or loop was detected and the route was muted.",
                "Review the route, then reset the breaker.",
                false,
            ),
            QueueOverflow => {
                ("Messages arrived faster than they could be processed.", "Reduce traffic and check slow outputs.", false)
            }
            MidiMessageInvalid => {
                ("A malformed MIDI message was received or entered.", "Check the sending device or the bytes entered.", false)
            }
            SysexTooLarge => {
                ("A SysEx message exceeded the size limit.", "Raise the limit in Settings if you trust the source.", false)
            }
            SysexIncomplete => ("A SysEx message did not finish.", "Resend it from the device.", true),
            ConfigInvalid => {
                ("The configuration did not pass validation.", "Restore the backup or fix the reported values.", false)
            }
            ConfigMigrationFailed => {
                ("The configuration version is not supported.", "Update MIDI Hub or restore a backup.", false)
            }
            ConfigWriteFailed => ("The file could not be written.", "Check disk space and folder permissions.", true),
            ProfileImportRejected => ("The imported file is invalid or unsafe.", "Choose a valid MIDI Hub export.", false),
            MidiExportFailed => {
                ("The recording cannot be written as a MIDI file.", "Check the recording, then try again.", false)
            }
            IpcUnavailable => ("The engine did not answer.", "Restart MIDI Hub.", true),
            EngineShutdownTimeout => ("The engine took too long to stop.", "Restart MIDI Hub.", false),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MidiError {
    pub code: ErrorCode,
    pub message: String,
    pub cause: String,
    pub next_step: String,
    pub recoverable: bool,
    #[serde(default)]
    pub endpoint_id: Option<String>,
    #[serde(default)]
    pub route_id: Option<String>,
    pub correlation_id: u64,
}

static CORRELATION: AtomicU64 = AtomicU64::new(1);

impl MidiError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        let (cause, next, recoverable) = code.guidance();
        MidiError {
            code,
            message: message.into(),
            cause: cause.into(),
            next_step: next.into(),
            recoverable,
            endpoint_id: None,
            route_id: None,
            correlation_id: CORRELATION.fetch_add(1, Ordering::Relaxed),
        }
    }
    pub fn endpoint(mut self, id: impl Into<String>) -> Self {
        self.endpoint_id = Some(id.into());
        self
    }
    pub fn route(mut self, id: impl Into<String>) -> Self {
        self.route_id = Some(id.into());
        self
    }
}

impl std::fmt::Display for MidiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?} #{}: {}", self.code, self.correlation_id, self.message)
    }
}
impl std::error::Error for MidiError {}

pub type Result<T> = std::result::Result<T, MidiError>;
