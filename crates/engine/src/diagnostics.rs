//! Local rotating log and a privacy-preserving diagnostic report. Neither ever
//! contains raw MIDI payloads.
use crate::engine::runtime::Snapshot;
use serde_json::json;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

const MAX_LOG_BYTES: u64 = 512 * 1024;
const KEPT_LOGS: u32 = 3;
const FILE: &str = "midi-hub.log";

/// Writes on a background thread so no MIDI path waits on disk.
pub struct Logger {
    tx: Mutex<crossbeam_channel::Sender<String>>,
}

impl Logger {
    pub fn new(dir: PathBuf) -> Logger {
        let (tx, rx) = crossbeam_channel::bounded::<String>(256);
        let _ = std::thread::Builder::new().name("log".into()).spawn(move || {
            while let Ok(line) = rx.recv() {
                let _ = append(&dir, &line);
            }
        });
        Logger { tx: Mutex::new(tx) }
    }
    pub fn line(&self, text: &str) {
        let line = format!("{} {}", crate::core::now_ms(), redact(text));
        let _ = self.tx.lock().unwrap_or_else(|e| e.into_inner()).try_send(line);
    }
}

fn append(dir: &PathBuf, line: &str) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    let path = dir.join(FILE);
    if fs::metadata(&path).is_ok_and(|m| m.len() > MAX_LOG_BYTES) {
        for i in (1..KEPT_LOGS).rev() {
            let _ = fs::rename(dir.join(format!("{FILE}.{i}")), dir.join(format!("{FILE}.{}", i + 1)));
        }
        fs::rename(&path, dir.join(format!("{FILE}.1")))?;
    }
    writeln!(fs::OpenOptions::new().create(true).append(true).open(path)?, "{line}")
}

/// Replace the user's profile path and account name.
pub fn redact(text: &str) -> String {
    let mut out = text.to_string();
    for (variable, replacement) in [("USERPROFILE", "~"), ("USERNAME", "<user>")] {
        let Ok(value) = std::env::var(variable) else { continue };
        if value.len() < 3 {
            continue;
        }
        out = replace_ignore_case(&out, &value, replacement);
        out = replace_ignore_case(&out, &value.replace('\\', "\\\\"), replacement);
    }
    out
}

fn replace_ignore_case(text: &str, needle: &str, with: &str) -> String {
    let hay = text.to_ascii_lowercase();
    let needle = needle.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(i) = hay[at..].find(&needle) {
        out.push_str(&text[at..at + i]);
        out.push_str(with);
        at += i + needle.len();
    }
    out.push_str(&text[at..]);
    out
}

/// The text the user previews and may export.
pub fn report(s: &Snapshot) -> String {
    #[cfg(windows)]
    let os = serde_json::to_value(crate::backend::windows::os_info()).unwrap_or_default();
    #[cfg(not(windows))]
    let os = serde_json::Value::Null;
    let value = json!({
        "product": "MIDI Hub",
        "version": crate::config::APP_VERSION,
        "generatedAtMs": crate::core::now_ms(),
        "windows": os,
        "engine": { "state": s.state, "paused": s.paused, "uptimeMs": s.uptime_ms },
        "backends": s.backends,
        "endpoints": s.endpoints,
        "routes": s.routes.iter().map(|r| json!({
            "id": r.id, "state": r.state, "detail": r.detail, "cyclic": r.cyclic, "counters": r.counters,
            "latency": s.route_latency.get(&r.id),
        })).collect::<Vec<_>>(),
        "counters": s.counters,
        "latency": s.latency,
        "stages": s.stages,
        "outputs": s.outputs,
        "queues": s.queues,
        "errors": s.errors,
        "note": "No MIDI message contents are included.",
    });
    redact(&serde_json::to_string_pretty(&value).unwrap_or_else(|e| e.to_string()))
}
