//! Tracks sounding notes and held pedals per destination, with the keys that
//! hold each one, so they are released at the right time and never stranded.
//!
//! MIDI 1.0 cannot tell two overlapping instances of one note apart. The policy:
//! - A key is identified by route, input channel and input note. Striking it
//!   again while held adds nothing: one release lets it go.
//! - Several keys (or routes) can be sent to one output note. Releases are held
//!   back until the last of them lets go, and then one Note Off is sent for each
//!   key that joined, so a synthesiser that stacks voices silences all of them.
use crate::core::{Message, MessageClass};
use std::collections::BTreeMap;

const PEDAL: u8 = 255;
/// Most releases sent for one output note.
const MAX_JOINED: u8 = 16;

/// The incoming key behind an output note: input channel and note (or pedal).
pub type Key = (u8, u8);

/// (destination, output channel, output note or `PEDAL`).
type Sounding = (String, u8, u8);

struct Held {
    owners: Vec<(String, Key)>,
    joined: u8,
}

/// What to do with a Note Off or pedal release.
#[derive(Debug, PartialEq, Eq)]
pub enum Release {
    /// Nothing is tracked: forward it like any other message.
    Untracked,
    /// Another key still holds this note: do not send it.
    StillHeld,
    /// The last holder let go: send it this many times, and do not drop it.
    Send(u8),
}

/// What stopping routes requires.
#[derive(Default)]
pub struct Released {
    /// (route, destination) pairs that held something.
    pub affected: Vec<(String, String)>,
    /// (route, destination, message) to send now.
    pub messages: Vec<(String, String, Message)>,
}

#[derive(Default)]
pub struct NoteTracker {
    held: BTreeMap<Sounding, Held>,
}

fn sounding(destination: &str, m: &Message) -> Option<(Sounding, bool)> {
    let channel = m.channel()?;
    let (note, on) = match m.class() {
        MessageClass::NoteOn => (m.data1(), true),
        MessageClass::NoteOff => (m.data1(), false),
        MessageClass::ControlChange if m.data1() == 64 => (PEDAL, m.data2() >= 64),
        _ => return None,
    };
    Some(((destination.to_string(), channel, note), on))
}

impl NoteTracker {
    /// Call after an output accepted a message that starts a note or pedal, or a
    /// channel-mode message that silences a channel.
    pub fn sent(&mut self, route: &str, destination: &str, key: Key, m: &Message) {
        if let Some((slot, true)) = sounding(destination, m) {
            let held = self.held.entry(slot).or_insert_with(|| Held { owners: vec![], joined: 0 });
            if !held.owners.iter().any(|(r, k)| r == route && *k == key) {
                held.owners.push((route.to_string(), key));
                held.joined = held.joined.saturating_add(1).min(MAX_JOINED);
            }
        } else if m.class() == MessageClass::ControlChange && matches!(m.data1(), 120 | 123) {
            let channel = m.channel();
            self.held.retain(|(d, c, note), _| !(d == destination && Some(*c) == channel && *note != PEDAL));
        }
    }

    /// Decide about a Note Off or pedal release before it is queued.
    pub fn release_key(&mut self, route: &str, destination: &str, key: Key, m: &Message) -> Release {
        let Some((slot, false)) = sounding(destination, m) else { return Release::Untracked };
        let Some(held) = self.held.get_mut(&slot) else { return Release::Untracked };
        held.owners.retain(|(r, k)| !(r == route && *k == key));
        if held.owners.is_empty() {
            let joined = held.joined;
            self.held.remove(&slot);
            Release::Send(joined)
        } else {
            Release::StillHeld
        }
    }

    /// Let go of everything the selected routes hold. A note another route still
    /// holds stays sounding.
    pub fn release(&mut self, select: impl Fn(&str, &str) -> bool) -> Released {
        let mut out = Released::default();
        self.held.retain(|(destination, channel, note), held| {
            let mut last = None;
            held.owners.retain(|(route, _)| {
                let go = select(route, destination);
                if go {
                    let pair = (route.clone(), destination.clone());
                    if !out.affected.contains(&pair) {
                        out.affected.push(pair);
                    }
                    last = Some(route.clone());
                }
                !go
            });
            if !held.owners.is_empty() {
                return true;
            }
            let route = last.unwrap_or_default();
            let message =
                if *note == PEDAL { Message::control_change(*channel, 64, 0) } else { Message::note_off(*channel, *note, 0) };
            for _ in 0..held.joined {
                out.messages.push((route.clone(), destination.clone(), message.clone()));
            }
            false
        });
        out
    }

    pub fn forget_destination(&mut self, destination: &str) {
        self.held.retain(|(d, _, _), _| d != destination);
    }

    /// Output notes and pedals currently sounding.
    pub fn len(&self) -> usize {
        self.held.len()
    }
    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }
}

/// Sustain off, All Notes Off and All Sound Off on all channels. System Reset
/// is deliberately never sent.
pub fn panic_messages() -> Vec<Message> {
    (0..16u8)
        .flat_map(|c| [Message::control_change(c, 64, 0), Message::control_change(c, 123, 0), Message::control_change(c, 120, 0)])
        .collect()
}
