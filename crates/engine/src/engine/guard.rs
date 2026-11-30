//! Per-route flood circuit breaker. Time is passed in so it is deterministic.
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub const DEFAULT_HOP_LIMIT: u8 = 8;
pub const DEFAULT_RATE_LIMIT: u32 = 3000;

/// A loop through Windows or another program is paced by its round trip (about
/// 1000 messages/s was measured), so it needs tighter limits than a flood.
/// Both scale with the user's flood limit.
const LOOP_ROUTE_DIVISOR: u32 = 6;
const REPEAT_DIVISOR: u32 = 10;

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// All messages on a route, per second.
    pub total: u32,
    /// Byte-identical messages on a route, per second.
    pub identical: u32,
}

impl Limits {
    /// `on_loop`: the route lies on a cycle the user acknowledged.
    pub fn new(flood_limit: u32, on_loop: bool) -> Limits {
        Limits {
            total: if on_loop { (flood_limit / LOOP_ROUTE_DIVISOR).max(100) } else { flood_limit },
            identical: (flood_limit / REPEAT_DIVISOR).max(100),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trip {
    Flood,
    Repeats,
}

#[derive(Debug, Clone, Default)]
pub struct Breaker {
    window_start: Option<Instant>,
    count: u32,
    /// Occurrences of each message in this window; bounded by the total limit.
    seen: HashMap<u64, u32>,
    tripped: bool,
}

impl Breaker {
    /// Counts one message. Returns a reason exactly once, when a limit is first
    /// exceeded within a one second window.
    pub fn record(&mut self, now: Instant, signature: u64, limits: Limits) -> Option<Trip> {
        if self.tripped {
            return None;
        }
        match self.window_start {
            Some(s) if now.saturating_duration_since(s) < Duration::from_secs(1) => self.count += 1,
            _ => {
                self.window_start = Some(now);
                self.count = 1;
                self.seen.clear();
            }
        }
        let same = self.seen.entry(signature).or_default();
        *same += 1;
        let trip = if self.count > limits.total {
            Some(Trip::Flood)
        } else if *same > limits.identical {
            Some(Trip::Repeats)
        } else {
            None
        };
        if trip.is_some() {
            self.trip();
        }
        trip
    }
    pub fn tripped(&self) -> bool {
        self.tripped
    }
    pub fn trip(&mut self) {
        self.tripped = true;
        self.seen = HashMap::new();
    }
    pub fn reset(&mut self) {
        *self = Breaker::default();
    }
}
