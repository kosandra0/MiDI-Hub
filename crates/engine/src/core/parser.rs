//! Parser for backends that deliver raw byte streams (running status,
//! interleaved real-time bytes, chunked SysEx). Bounded and panic free.
use super::error::ErrorCode;
use super::message::{expected_len, Message};

#[derive(Debug, PartialEq)]
pub enum Parsed {
    Message(Message),
    Error(ErrorCode),
}

pub struct StreamParser {
    buf: Vec<u8>,
    running: Option<u8>,
    sysex: bool,
    /// Discarding the remainder of an oversized SysEx.
    skipping: bool,
    max_sysex: usize,
}

impl StreamParser {
    pub fn new(max_sysex: usize) -> Self {
        StreamParser { buf: Vec::with_capacity(16), running: None, sysex: false, skipping: false, max_sysex: max_sysex.max(2) }
    }

    /// True while a SysEx transfer is unfinished.
    pub fn in_sysex(&self) -> bool {
        self.sysex || self.skipping
    }

    /// Abandon a partial message (timeout or device loss).
    pub fn abort(&mut self) -> Option<ErrorCode> {
        let was = self.sysex;
        self.reset();
        was.then_some(ErrorCode::SysexIncomplete)
    }

    fn reset(&mut self) {
        self.buf.clear();
        self.running = None;
        self.sysex = false;
        self.skipping = false;
    }

    pub fn push(&mut self, data: &[u8], out: &mut Vec<Parsed>) {
        for &b in data {
            self.byte(b, out);
        }
    }

    fn byte(&mut self, b: u8, out: &mut Vec<Parsed>) {
        // Real-time bytes may appear anywhere and do not disturb state.
        if b >= 0xF8 {
            match Message::new(&[b]) {
                Some(m) => out.push(Parsed::Message(m)),
                None => out.push(Parsed::Error(ErrorCode::MidiMessageInvalid)),
            }
            return;
        }
        if self.skipping {
            if b == 0xF7 {
                self.skipping = false;
                return;
            }
            if b < 0x80 {
                return;
            }
            self.skipping = false;
        }
        if self.sysex {
            if b < 0x80 || b == 0xF7 {
                if self.buf.len() >= self.max_sysex {
                    self.reset();
                    self.skipping = b != 0xF7;
                    out.push(Parsed::Error(ErrorCode::SysexTooLarge));
                    return;
                }
                self.buf.push(b);
                if b == 0xF7 {
                    let bytes = std::mem::take(&mut self.buf);
                    self.sysex = false;
                    if let Some(m) = Message::new(&bytes) {
                        out.push(Parsed::Message(m));
                    }
                }
                return;
            }
            self.reset();
            out.push(Parsed::Error(ErrorCode::SysexIncomplete));
        }
        if b >= 0x80 {
            if !self.buf.is_empty() {
                self.buf.clear();
                out.push(Parsed::Error(ErrorCode::MidiMessageInvalid));
            }
            self.running = (b < 0xF0).then_some(b);
            if b == 0xF0 {
                self.sysex = true;
                self.buf.push(b);
                return;
            }
            match expected_len(b) {
                None => out.push(Parsed::Error(ErrorCode::MidiMessageInvalid)),
                Some(1) => out.extend(Message::new(&[b]).map(Parsed::Message)),
                Some(_) => self.buf.push(b),
            }
            return;
        }
        if self.buf.is_empty() {
            match self.running {
                Some(s) => self.buf.push(s),
                None => {
                    out.push(Parsed::Error(ErrorCode::MidiMessageInvalid));
                    return;
                }
            }
        }
        self.buf.push(b);
        if Some(self.buf.len()) == expected_len(self.buf[0]) {
            if let Some(m) = Message::new(&self.buf) {
                out.push(Parsed::Message(m));
            }
            self.buf.clear();
        }
    }
}
