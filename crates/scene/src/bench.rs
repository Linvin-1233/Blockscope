//! Shared output formatting for opt-in scene microbenchmarks.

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
