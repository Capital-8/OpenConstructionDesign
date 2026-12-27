//! Probe, never joins: counters of the first 3D pictures.
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use web_time::Instant;

pub static PUMP_US: AtomicU64 = AtomicU64::new(0);
pub static RUN_US: AtomicU64 = AtomicU64::new(0);
pub static HELD_US: AtomicU64 = AtomicU64::new(0);
pub static CLOSED: AtomicU64 = AtomicU64::new(0);

pub fn add(c: &AtomicU64, since: Instant) {
    c.fetch_add(since.elapsed().as_micros() as u64, Relaxed);
}

/// Milliseconds since the last call.
pub fn take_ms(c: &AtomicU64) -> f64 {
    c.swap(0, Relaxed) as f64 / 1000.0
}
