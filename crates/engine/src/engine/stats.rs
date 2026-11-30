//! Counters (Appendix F of the specification) and latency percentiles.
use serde::Serialize;

#[derive(Debug, Clone, Default, Serialize)]
pub struct Counters {
    pub messages_received_total: u64,
    pub messages_parsed_total: u64,
    pub messages_invalid_total: u64,
    pub messages_filtered_total: u64,
    pub messages_mapped_total: u64,
    pub messages_sent_total: u64,
    pub messages_send_failed_total: u64,
    pub messages_queue_overflow_total: u64,
    pub monitor_rows_sampled_total: u64,
    pub feedback_breaker_trips_total: u64,
    pub route_reconnect_attempts_total: u64,
    pub route_reconnect_failures_total: u64,
    pub sysex_bytes_received_total: u64,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Latency {
    pub samples: usize,
    pub median_us: u64,
    pub p95_us: u64,
    pub p99_us: u64,
    pub max_us: u64,
}

/// Fixed-size ring of the most recent durations (4096 unless stated).
#[derive(Default, Clone)]
pub struct LatencyRing<const N: usize = 4096> {
    data: Vec<u64>,
    next: usize,
}

impl<const N: usize> LatencyRing<N> {
    pub fn push(&mut self, us: u64) {
        if self.data.len() < N {
            self.data.push(us);
        } else {
            self.data[self.next] = us;
        }
        self.next = (self.next + 1) % N;
    }
    pub fn summary(&self) -> Latency {
        if self.data.is_empty() {
            return Latency::default();
        }
        let mut s = self.data.clone();
        let len = s.len();
        let max_us = s.iter().copied().max().unwrap_or(0);
        // Nearest-rank percentiles. Only three positions are needed, so the
        // samples are partitioned instead of fully sorted, highest rank first.
        let rank = |p: usize| (len * p).div_ceil(100).max(1) - 1;
        let mut upto = len;
        let [p99_us, p95_us, median_us] = [99, 95, 50].map(|p| {
            let i = rank(p).min(upto - 1);
            let value = *s[..upto].select_nth_unstable(i).1;
            upto = i + 1;
            value
        });
        Latency { samples: len, median_us, p95_us, p99_us, max_us }
    }
}
