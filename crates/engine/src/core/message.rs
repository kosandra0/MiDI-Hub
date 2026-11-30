//! One complete MIDI 1.0 message (raw bytes plus a semantic view).
//! UMP / MIDI 2.0 is not transformed in v1.0; see docs/decisions.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MessageClass {
    NoteOn,
    NoteOff,
    PolyAftertouch,
    ControlChange,
    ProgramChange,
    ChannelPressure,
    PitchBend,
    SystemCommon,
    SystemRealTime,
    Sysex,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    bytes: Vec<u8>,
}

/// Expected total length for a status byte; `None` for SysEx or undefined.
pub fn expected_len(status: u8) -> Option<usize> {
    match status {
        0x80..=0xBF | 0xE0..=0xEF => Some(3),
        0xC0..=0xDF => Some(2),
        0xF1 | 0xF3 => Some(2),
        0xF2 => Some(3),
        0xF6 | 0xF8 | 0xFA | 0xFB | 0xFC | 0xFE | 0xFF => Some(1),
        _ => None,
    }
}

impl Message {
    /// Validates that `bytes` is exactly one complete, well formed message.
    pub fn new(bytes: &[u8]) -> Option<Message> {
        let status = *bytes.first()?;
        let valid = if status == 0xF0 {
            bytes.len() >= 2 && bytes[bytes.len() - 1] == 0xF7 && bytes[1..bytes.len() - 1].iter().all(|b| *b < 0x80)
        } else {
            expected_len(status) == Some(bytes.len()) && bytes[1..].iter().all(|b| *b < 0x80)
        };
        valid.then(|| Message { bytes: bytes.to_vec() })
    }

    fn channel_msg(status: u8, channel: u8, data: &[u8]) -> Message {
        let mut bytes = vec![status | (channel & 0x0F)];
        bytes.extend(data.iter().map(|d| d & 0x7F));
        Message { bytes }
    }
    /// `channel` is the internal 0-15 value.
    pub fn note_on(channel: u8, note: u8, velocity: u8) -> Message {
        Self::channel_msg(0x90, channel, &[note, velocity])
    }
    pub fn note_off(channel: u8, note: u8, velocity: u8) -> Message {
        Self::channel_msg(0x80, channel, &[note, velocity])
    }
    pub fn control_change(channel: u8, controller: u8, value: u8) -> Message {
        Self::channel_msg(0xB0, channel, &[controller, value])
    }
    pub fn program_change(channel: u8, program: u8) -> Message {
        Self::channel_msg(0xC0, channel, &[program])
    }
    pub fn pitch_bend(channel: u8, value14: u16) -> Message {
        let v = value14.min(16383);
        Self::channel_msg(0xE0, channel, &[(v & 0x7F) as u8, (v >> 7) as u8])
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    pub fn status(&self) -> u8 {
        self.bytes[0]
    }
    pub fn data1(&self) -> u8 {
        self.bytes.get(1).copied().unwrap_or(0)
    }
    pub fn data2(&self) -> u8 {
        self.bytes.get(2).copied().unwrap_or(0)
    }
    /// Internal 0-15 channel of a channel message.
    pub fn channel(&self) -> Option<u8> {
        (self.status() < 0xF0).then(|| self.status() & 0x0F)
    }

    /// Semantic class: a Note On with velocity zero is a Note Off.
    pub fn class(&self) -> MessageClass {
        use MessageClass::*;
        match self.status() & 0xF0 {
            0x80 => NoteOff,
            0x90 if self.data2() == 0 => NoteOff,
            0x90 => NoteOn,
            0xA0 => PolyAftertouch,
            0xB0 => ControlChange,
            0xC0 => ProgramChange,
            0xD0 => ChannelPressure,
            0xE0 => PitchBend,
            _ => match self.status() {
                0xF0 => Sysex,
                0xF1..=0xF7 => SystemCommon,
                0xF8..=0xFF => SystemRealTime,
                _ => Unknown,
            },
        }
    }
    pub fn note(&self) -> Option<u8> {
        matches!(self.status() & 0xF0, 0x80 | 0x90 | 0xA0).then(|| self.data1())
    }
    pub fn pitch_value(&self) -> Option<u16> {
        (self.status() & 0xF0 == 0xE0).then(|| self.data1() as u16 | ((self.data2() as u16) << 7))
    }

    pub fn with_channel(&self, channel: u8) -> Message {
        let mut m = self.clone();
        if m.channel().is_some() {
            m.bytes[0] = (m.bytes[0] & 0xF0) | (channel & 0x0F);
        }
        m
    }
    /// Replace a data byte of a channel message; the value is clamped to 7 bit.
    pub fn with_data(&self, index: usize, value: i32) -> Message {
        let mut m = self.clone();
        if m.channel().is_some() && index >= 1 && index < m.bytes.len() {
            m.bytes[index] = value.clamp(0, 127) as u8;
        }
        m
    }
    /// Canonical Note Off for a velocity-zero Note On.
    pub fn normalized(&self) -> Message {
        if self.status() & 0xF0 == 0x90 && self.data2() == 0 {
            Message::note_off(self.status() & 0x0F, self.data1(), 0)
        } else {
            self.clone()
        }
    }

    /// Short human readable description. SysEx content is never expanded.
    pub fn describe(&self) -> String {
        use MessageClass::*;
        match self.class() {
            NoteOn => format!("Note On {} ({}) vel {}", note_name(self.data1()), self.data1(), self.data2()),
            NoteOff => format!("Note Off {} ({}) vel {}", note_name(self.data1()), self.data1(), self.data2()),
            PolyAftertouch => format!("Poly Pressure {} value {}", note_name(self.data1()), self.data2()),
            ControlChange => match cc_name(self.data1()) {
                Some(n) => format!("CC {} {} value {}", self.data1(), n, self.data2()),
                None => format!("CC {} value {}", self.data1(), self.data2()),
            },
            ProgramChange => format!("Program {} (wire {})", self.data1() as u16 + 1, self.data1()),
            ChannelPressure => format!("Channel Pressure {}", self.data1()),
            PitchBend => {
                let v = self.pitch_value().unwrap_or(8192) as i32;
                format!("Pitch Bend {:+} (raw {})", v - 8192, v)
            }
            SystemCommon => format!("System Common 0x{:02X}", self.status()),
            SystemRealTime => match self.status() {
                0xF8 => "Clock".into(),
                0xFA => "Start".into(),
                0xFB => "Continue".into(),
                0xFC => "Stop".into(),
                0xFE => "Active Sensing".into(),
                0xFF => "System Reset".into(),
                s => format!("Real-Time 0x{s:02X}"),
            },
            Sysex => {
                let maker = match self.bytes.get(1) {
                    Some(0x00) if self.bytes.len() >= 5 => format!("00 {:02X} {:02X}", self.bytes[2], self.bytes[3]),
                    Some(b) if *b != 0xF7 => format!("{b:02X}"),
                    _ => "none".into(),
                };
                format!("SysEx {} bytes, manufacturer {}", self.bytes.len(), maker)
            }
            Unknown => "Unknown".into(),
        }
    }
}

pub fn note_name(note: u8) -> String {
    const N: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    format!("{}{}", N[(note % 12) as usize], (note / 12) as i32 - 1)
}

pub fn cc_name(cc: u8) -> Option<&'static str> {
    Some(match cc {
        0 => "Bank Select",
        1 => "Modulation",
        7 => "Volume",
        10 => "Pan",
        11 => "Expression",
        32 => "Bank Select LSB",
        64 => "Sustain",
        66 => "Sostenuto",
        67 => "Soft Pedal",
        71 => "Resonance",
        74 => "Brightness",
        91 => "Reverb",
        93 => "Chorus",
        120 => "All Sound Off",
        121 => "Reset Controllers",
        123 => "All Notes Off",
        _ => return None,
    })
}
