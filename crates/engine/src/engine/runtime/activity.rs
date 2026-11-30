//! What each open input is playing, for the interface's live view. Updated on
//! the engine thread under the telemetry lock it already takes per message.
use crate::core::Message;
use serde::Serialize;
use std::time::{Duration, Instant};

/// How long a struck note is still reported, so that a tap shorter than the
/// interface's polling gap is seen.
const FLASH: Duration = Duration::from_millis(250);
const MAX_STRUCK: usize = 64;

#[derive(Default)]
pub(crate) struct Keys {
    /// One bit per note number.
    held: u128,
    struck: Vec<(u8, Instant)>,
    last: Option<u8>,
    velocity: u8,
    count: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SourceNotes {
    /// Endpoint id of the input.
    pub source: String,
    pub held: Vec<u8>,
    pub struck: Vec<u8>,
    pub last_note: Option<u8>,
    pub velocity: u8,
    /// Note Ons since the input was opened.
    pub count: u64,
}

impl Keys {
    pub fn observe(&mut self, message: &Message, at: Instant) {
        let bytes = message.bytes();
        let (Some(&status), Some(&first), Some(&second)) = (bytes.first(), bytes.get(1), bytes.get(2)) else { return };
        let bit = 1u128 << (first & 0x7F);
        match status & 0xF0 {
            0x90 if second > 0 => {
                self.held |= bit;
                self.last = Some(first);
                self.velocity = second;
                self.count += 1;
                self.struck.retain(|(_, t)| at.duration_since(*t) < FLASH);
                if self.struck.len() < MAX_STRUCK {
                    self.struck.push((first, at));
                }
            }
            0x80 | 0x90 => self.held &= !bit,
            // All Sound Off and All Notes Off from the keyboard itself.
            0xB0 if first == 120 || first == 123 => self.held = 0,
            _ => {}
        }
    }

    pub fn release_all(&mut self) {
        self.held = 0;
    }

    pub fn report(&self, source: &str, now: Instant) -> SourceNotes {
        let mut struck: Vec<u8> = self.struck.iter().filter(|(_, t)| now.duration_since(*t) < FLASH).map(|(n, _)| *n).collect();
        struck.sort_unstable();
        struck.dedup();
        SourceNotes {
            source: source.to_string(),
            held: (0..128u8).filter(|n| self.held & (1u128 << n) != 0).collect(),
            struck,
            last_note: self.last,
            velocity: self.velocity,
            count: self.count,
        }
    }
}
