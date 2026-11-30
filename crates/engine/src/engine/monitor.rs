//! Bounded diagnostic history. Dropping or sampling rows never affects routing.
use crate::core::{Message, MessageClass};
use serde::Serialize;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub const MAX_HISTORY: usize = 20_000;
pub const MAX_ROW_BYTES: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RowKind {
    Ingress,
    Egress,
    Filtered,
    Error,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorRow {
    pub seq: u64,
    pub time_ms: u64,
    pub kind: RowKind,
    pub endpoint: String,
    pub route: Option<String>,
    pub channel: Option<u8>,
    pub message_class: Option<MessageClass>,
    pub summary: String,
    pub bytes: Vec<u8>,
    /// Full length; `bytes` may be truncated.
    pub length: usize,
    pub status: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MonitorBatch {
    pub rows: Vec<MonitorRow>,
    pub last_seq: u64,
    /// Rows omitted from the display (rate limit); routing was unaffected.
    pub sampled_total: u64,
    pub enabled: bool,
}

pub struct Monitor {
    rows: VecDeque<MonitorRow>,
    next_seq: u64,
    capacity: usize,
    rate: u32,
    window: Instant,
    in_window: u32,
    pub enabled: bool,
    pub sampled_total: u64,
}

impl Monitor {
    pub fn new(capacity: usize, rate_per_sec: u32) -> Self {
        let mut m = Monitor {
            rows: VecDeque::new(),
            next_seq: 1,
            capacity: 0,
            rate: 0,
            window: Instant::now(),
            in_window: 0,
            enabled: true,
            sampled_total: 0,
        };
        m.configure(capacity, rate_per_sec, true);
        m
    }

    pub fn configure(&mut self, capacity: usize, rate_per_sec: u32, enabled: bool) {
        self.capacity = capacity.clamp(100, MAX_HISTORY);
        self.rate = rate_per_sec.clamp(50, 10_000);
        self.enabled = enabled;
        while self.rows.len() > self.capacity {
            self.rows.pop_front();
        }
    }

    pub fn push(&mut self, kind: RowKind, endpoint: &str, route: Option<&str>, message: Option<&Message>, status: &str) {
        if !self.enabled {
            return;
        }
        if self.window.elapsed() >= Duration::from_secs(1) {
            self.window = Instant::now();
            self.in_window = 0;
        }
        if self.in_window >= self.rate {
            self.sampled_total += 1;
            return;
        }
        self.in_window += 1;
        let bytes = message.map(|m| m.bytes()).unwrap_or(&[]);
        // SysEx content is not retained beyond a short identifying prefix.
        let keep = if message.is_some_and(|m| m.status() == 0xF0) { 8 } else { MAX_ROW_BYTES };
        self.rows.push_back(MonitorRow {
            seq: self.next_seq,
            time_ms: crate::core::now_ms(),
            kind,
            endpoint: endpoint.into(),
            route: route.map(str::to_string),
            channel: message.and_then(|m| m.channel()).map(|c| c + 1),
            message_class: message.map(|m| m.class()),
            summary: message.map(|m| m.describe()).unwrap_or_default(),
            bytes: bytes[..bytes.len().min(keep)].to_vec(),
            length: bytes.len(),
            status: status.into(),
        });
        self.next_seq += 1;
        if self.rows.len() > self.capacity {
            self.rows.pop_front();
        }
    }

    pub fn since(&self, after: u64, limit: usize) -> MonitorBatch {
        let start = self.rows.partition_point(|r| r.seq <= after);
        let start = start.max(self.rows.len().saturating_sub(limit));
        MonitorBatch {
            rows: self.rows.range(start..).cloned().collect(),
            last_seq: self.next_seq - 1,
            sampled_total: self.sampled_total,
            enabled: self.enabled,
        }
    }

    pub fn clear(&mut self) {
        self.rows.clear();
    }
}
