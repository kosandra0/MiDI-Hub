//! Standard MIDI File (SMF 1.0) export of a recording.
//!
//! A recording holds monotonic times, not musical ones. The file therefore
//! declares a fixed 120 BPM (500,000 µs per quarter note) at 960 ticks per
//! quarter, which places every event within about 0.26 ms of its recorded time
//! when played back at that tempo. No tempo or bar information is claimed.
//!
//! Real-time messages (clock, start, stop, active sensing, reset) have no
//! proper place in a file and are left out; the number is reported.
use super::recorder::{Recording, MAX_FILE_BYTES};
use crate::core::{ErrorCode, Message, MidiError};
use serde::{Deserialize, Serialize};

pub const TICKS_PER_QUARTER: u16 = 960;
pub const TEMPO_US_PER_QUARTER: u32 = 500_000;
const MAX_OUTPUT: usize = MAX_FILE_BYTES as usize;
/// The header counts tracks in 16 bits; one is the tempo track.
const MAX_SOURCES: usize = u16::MAX as usize - 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SmfType {
    /// Format 0: everything in one track.
    Single,
    /// Format 1: a tempo track, then one track per recorded source.
    Multi,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SmfSummary {
    /// Recorded messages written.
    pub events: usize,
    pub tracks: usize,
    pub omitted_real_time: usize,
    /// Note Offs added for notes still held when recording stopped.
    pub closed_notes: usize,
}

#[derive(Debug)]
pub struct SmfFile {
    pub bytes: Vec<u8>,
    pub summary: SmfSummary,
}

/// Seven bits per byte, most significant first; all but the last have bit 7 set.
pub fn write_vlq(out: &mut Vec<u8>, value: u32) {
    let value = value.min(0x0FFF_FFFF);
    for shift in [21, 14, 7] {
        if value >> shift != 0 {
            out.push((value >> shift) as u8 | 0x80);
        }
    }
    out.push((value & 0x7F) as u8);
}

fn tick(t_us: u64) -> u32 {
    let scaled = u128::from(t_us) * u128::from(TICKS_PER_QUARTER) + u128::from(TEMPO_US_PER_QUARTER / 2);
    (scaled / u128::from(TEMPO_US_PER_QUARTER)).min(0x0FFF_FFFF) as u32
}

#[derive(Default)]
struct Track {
    data: Vec<u8>,
    at: u32,
    /// Notes sounding in this track, by (channel, note).
    held: Vec<(u8, u8)>,
}

impl Track {
    fn delta(&mut self, at: u32) {
        write_vlq(&mut self.data, at - self.at);
        self.at = at;
    }
    fn meta(&mut self, at: u32, kind: u8, content: &[u8]) {
        self.delta(at);
        self.data.extend([0xFF, kind]);
        write_vlq(&mut self.data, content.len() as u32);
        self.data.extend_from_slice(content);
    }
    fn message(&mut self, at: u32, m: &Message) {
        let bytes = m.bytes();
        self.delta(at);
        match bytes[0] {
            // F0 <length> <data including the closing F7>
            0xF0 => {
                self.data.push(0xF0);
                write_vlq(&mut self.data, (bytes.len() - 1) as u32);
                self.data.extend_from_slice(&bytes[1..]);
            }
            // System common messages go in an "escape" event: F7 <length> <bytes>
            0xF1..=0xF7 => {
                self.data.push(0xF7);
                write_vlq(&mut self.data, bytes.len() as u32);
                self.data.extend_from_slice(bytes);
            }
            status => {
                // Every channel message carries its status byte (no running status).
                self.data.extend_from_slice(bytes);
                let key = (status & 0x0F, m.data1());
                match status & 0xF0 {
                    0x90 if m.data2() > 0 => self.held.push(key),
                    0x80 | 0x90 => {
                        if let Some(i) = self.held.iter().position(|k| *k == key) {
                            self.held.remove(i);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    /// End any held notes at `end`, close the track, and append its chunk.
    fn finish(mut self, end: u32, out: &mut Vec<u8>) -> usize {
        let end = end.max(self.at);
        let held = std::mem::take(&mut self.held);
        for &(channel, note) in &held {
            self.delta(end);
            self.data.extend([0x80 | channel, note, 0]);
        }
        self.meta(end, 0x2F, &[]);
        out.extend_from_slice(b"MTrk");
        out.extend_from_slice(&(self.data.len() as u32).to_be_bytes());
        out.extend_from_slice(&self.data);
        held.len()
    }
}

/// Build the file. `source_name` supplies track names for [`SmfType::Multi`].
pub fn export(recording: &Recording, kind: SmfType, source_name: impl Fn(&str) -> String) -> Result<SmfFile, MidiError> {
    let fail = |m: &str| MidiError::new(ErrorCode::MidiExportFailed, m);
    recording.validate().map_err(|e| fail(&e.message))?;
    if recording.events.is_empty() {
        return Err(fail("there is nothing recorded"));
    }
    let tempo = TEMPO_US_PER_QUARTER.to_be_bytes();
    let mut summary = SmfSummary::default();
    // Track index by source, in the order sources first play.
    let mut sources: std::collections::HashMap<&str, usize> = Default::default();
    let mut tracks: Vec<Track> = vec![Track::default()];
    tracks[0].meta(0, 0x51, &tempo[1..]);
    let mut size = 0usize;
    let end = recording.events.last().map_or(0, |e| tick(e.t_us));
    for event in &recording.events {
        let message = Message::new(&event.bytes).ok_or_else(|| fail("the recording contains an invalid MIDI message"))?;
        if message.status() >= 0xF8 {
            summary.omitted_real_time += 1;
            continue;
        }
        // A generous bound per event, checked before anything grows further.
        size += event.bytes.len() + 10;
        if size > MAX_OUTPUT {
            return Err(fail("the file would be larger than 32 MB"));
        }
        let index = match kind {
            SmfType::Single => 0,
            SmfType::Multi => match sources.get(event.source.as_str()) {
                Some(&i) => i,
                None => {
                    if sources.len() >= MAX_SOURCES {
                        return Err(fail("the recording has too many sources for one file"));
                    }
                    let mut track = Track::default();
                    track.meta(0, 0x03, source_name(&event.source).as_bytes());
                    size += track.data.len() + 16;
                    tracks.push(track);
                    sources.insert(&event.source, tracks.len() - 1);
                    tracks.len() - 1
                }
            },
        };
        tracks[index].message(tick(event.t_us), &message);
        summary.events += 1;
    }
    if summary.events == 0 {
        return Err(fail("only clock and other real-time messages were recorded; a MIDI file cannot hold them"));
    }
    summary.tracks = tracks.len();
    let mut bytes = Vec::with_capacity(size + 64);
    bytes.extend_from_slice(b"MThd");
    bytes.extend_from_slice(&6u32.to_be_bytes());
    bytes.extend_from_slice(&u16::from(kind == SmfType::Multi).to_be_bytes());
    bytes.extend_from_slice(&(tracks.len() as u16).to_be_bytes());
    bytes.extend_from_slice(&TICKS_PER_QUARTER.to_be_bytes());
    for track in tracks {
        summary.closed_notes += track.finish(end, &mut bytes);
    }
    Ok(SmfFile { bytes, summary })
}
