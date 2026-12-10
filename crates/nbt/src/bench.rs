//! Shared timing utilities for opt-in parser microbenchmarks.
//!
//! These tests are excluded from ordinary test runs and from production builds.

use std::time::Duration;

pub const SAMPLES: usize = 15;

pub fn print_summary(label: &str, values: &mut [f64]) {
    values.sort_by(f64::total_cmp);
    println!(
        "{label}: median_ms={:.6} range_ms={:.6}-{:.6} samples={}",
        values[values.len() / 2],
        values[0],
        values[values.len() - 1],
        values.len()
    );
}

pub fn measure<T>(mut operation: impl FnMut() -> T) -> (T, Duration) {
    let started = std::time::Instant::now();
    let value = operation();
    let elapsed = started.elapsed();
    std::hint::black_box(&value);
    (value, elapsed)
}
