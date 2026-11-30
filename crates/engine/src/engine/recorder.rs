//! Opt-in local recording of ingress events in a versioned JSON format.
use crate::core::{ErrorCode, Message, MidiError};
use serde::{Deserialize, Serialize};
use std::time::Instant;

pub const MAX_EVENTS: usize = 200_000;
pub const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;
pub const FORMAT: &str = "midi-hub-recording";

/// Roughly what one event takes in the saved file: its fields, and up to four
/// characters per MIDI byte.
fn saved_size(source: &str, bytes: usize) -> u64 {
    (48 + source.len() + bytes * 4) as u64
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RecordedEvent {
    /// Microseconds from the start of the recording (monotonic).
    pub t_us: u64,
    pub source: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Recording {
    pub format: String,
    pub version: u32,
    pub created_ms: u64,
    pub events: Vec<RecordedEvent>,
}

impl Recording {
    pub fn validate(&self) -> Result<(), MidiError> {
        let bad = |m: &str| Err(MidiError::new(ErrorCode::ProfileImportRejected, m));
        if self.format != FORMAT || self.version != 1 {
            return bad("not a MIDI Hub recording (version 1)");
        }
        if self.events.len() > MAX_EVENTS {
            return bad("recording has too many events");
        }
        if self.events.windows(2).any(|w| w[1].t_us < w[0].t_us) {
            return bad("event times go backwards");
        }
        if self.events.last().is_some_and(|e| e.t_us > 24 * 3600 * 1_000_000) {
            return bad("recording is longer than 24 hours");
        }
        if self.events.iter().any(|e| Message::new(&e.bytes).is_none()) {
            return bad("recording contains an invalid MIDI message");
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct Recorder {
    started: Option<Instant>,
    include_sysex: bool,
    pub recording: Recording,
    pub full: bool,
    /// Estimated size of the saved file so far.
    size: u64,
}

impl Recorder {
    pub fn start(&mut self, include_sysex: bool) {
        self.recording = Recording { format: FORMAT.into(), version: 1, created_ms: crate::core::now_ms(), events: vec![] };
        self.started = Some(Instant::now());
        self.include_sysex = include_sysex;
        self.full = false;
        self.size = 0;
    }
    pub fn stop(&mut self) {
        self.started = None;
    }
    pub fn active(&self) -> bool {
        self.started.is_some()
    }
    pub fn capture(&mut self, source: &str, m: &Message, at: Instant) {
        let Some(start) = self.started else { return };
        if m.status() == 0xF0 && !self.include_sysex {
            return;
        }
        let size = saved_size(source, m.bytes().len());
        // Bounded by size as well as count, so a saved take can be loaded again.
        if self.recording.events.len() >= MAX_EVENTS || self.size + size > MAX_FILE_BYTES - 1024 {
            self.full = true;
            self.started = None;
            return;
        }
        let t_us = at.saturating_duration_since(start).as_micros() as u64;
        let t_us = self.recording.events.last().map_or(t_us, |e| t_us.max(e.t_us));
        self.size += size;
        self.recording.events.push(RecordedEvent { t_us, source: source.into(), bytes: m.bytes().to_vec() });
    }
}
