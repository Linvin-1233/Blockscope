//! Memory accounting, kept in three separate currencies.
//!
//! Three numbers that look alike and mean different things:
//!
//! - **Container logical capacity**: `capacity() * size_of::<T>()` summed over
//!   the containers the diagnostic owns. A `Vec` grown by doubling can hold
//!   twice its length, so this uses `capacity()`, never `len()`. It is not
//!   resident memory.
//! - **Process memory**: what the operating system reports. Current and peak are
//!   different numbers, and the peak is a high-water mark for the whole process,
//!   not the allocation of any one stage.
//! - **Cell allocation budget**: the `--max-cells` cap times the cell size. It
//!   bounds the `Cell` array and nothing else.
//!
//! Nothing here adds the three together, and no figure is filled in from another
//! currency when a platform cannot provide it.

use std::mem::size_of;

/// Bytes per `Cell`. Pinned by a test in `attribution.rs`.
pub const CELL_BYTES: u64 = 24;

/// The default `--max-cells` cap: 2^24 cells, 384 MiB of `Cell` array.
pub const DEFAULT_MAX_CELLS: usize = 1 << 24;

/// Logical capacity of a container with `capacity` elements of type `T`.
///
/// Takes the capacity rather than the container so a caller cannot accidentally
/// pass a length.
pub fn logical_bytes_of<T>(capacity: usize) -> u64 {
    capacity as u64 * size_of::<T>() as u64
}

/// Logical capacity of a `Vec<bool>`, which stores bits rather than bytes.
pub fn logical_bits_bytes(capacity_bits: usize) -> u64 {
    capacity_bits.div_ceil(8) as u64
}

/// Whether a platform could answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    /// The platform probe answered.
    Measured,
    /// The platform or the probe could not answer, for this reason. The report
    /// prints this rather than substituting another number.
    Unavailable(&'static str),
}

impl Availability {
    pub fn is_measured(self) -> bool {
        matches!(self, Self::Measured)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Measured => "measured",
            Self::Unavailable(reason) => reason,
        }
    }
}

/// What the operating system reports for this process.
///
/// `current_bytes` and `peak_bytes` are distinct: the peak is a high-water mark
/// for the whole process since it started, so it includes everything the process
/// did before the diagnostic ran, and it is never the allocation of one stage.
#[derive(Debug, Clone, Copy)]
pub struct ProcessMemory {
    pub current_bytes: Option<u64>,
    pub peak_bytes: Option<u64>,
    /// Private (commit) bytes where the platform distinguishes it from the
    /// working set.
    pub private_bytes: Option<u64>,
    pub availability: Availability,
    /// Where the numbers came from, printed in the report.
    pub source: &'static str,
}

impl ProcessMemory {
    pub fn unavailable(reason: &'static str) -> Self {
        Self {
            current_bytes: None,
            peak_bytes: None,
            private_bytes: None,
            availability: Availability::Unavailable(reason),
            source: "none",
        }
    }
}

/// Probe the current process.
pub fn probe_process_memory() -> ProcessMemory {
    #[cfg(windows)]
    {
        probe_windows()
    }
    #[cfg(target_os = "linux")]
    {
        probe_linux()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        ProcessMemory::unavailable("no process memory probe on this platform")
    }
}

#[cfg(windows)]
fn probe_windows() -> ProcessMemory {
    use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Threading::GetCurrentProcess;

    let mut counters = PROCESS_MEMORY_COUNTERS {
        cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..PROCESS_MEMORY_COUNTERS::default()
    };
    // SAFETY: `GetCurrentProcess` returns a pseudo-handle that needs no closing,
    // and `counters` is a live, correctly sized `PROCESS_MEMORY_COUNTERS` whose
    // `cb` field states its size, which is the contract the API requires.
    let status = unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
    match status {
        Ok(()) => ProcessMemory {
            current_bytes: Some(counters.WorkingSetSize as u64),
            peak_bytes: Some(counters.PeakWorkingSetSize as u64),
            private_bytes: Some(counters.PagefileUsage as u64),
            availability: Availability::Measured,
            source: "GetProcessMemoryInfo",
        },
        Err(_) => ProcessMemory::unavailable("GetProcessMemoryInfo failed"),
    }
}

#[cfg(target_os = "linux")]
fn probe_linux() -> ProcessMemory {
    let Ok(status) = std::fs::read_to_string("/proc/self/status") else {
        return ProcessMemory::unavailable("/proc/self/status unreadable");
    };
    let field = |name: &str| -> Option<u64> {
        status
            .lines()
            .find(|line| line.starts_with(name))
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|value| value.parse::<u64>().ok())
            .map(|kilobytes| kilobytes * 1024)
    };
    let current = field("VmRSS:");
    let peak = field("VmHWM:");
    if current.is_none() && peak.is_none() {
        return ProcessMemory::unavailable("/proc/self/status has no VmRSS or VmHWM");
    }
    ProcessMemory {
        current_bytes: current,
        peak_bytes: peak,
        private_bytes: None,
        availability: Availability::Measured,
        source: "/proc/self/status",
    }
}

/// The diagnostic's own retained containers, by logical capacity.
#[derive(Debug, Clone, Copy, Default)]
pub struct DiagnosticMemory {
    /// The `Cell` array: `capacity * 24`.
    pub cells: u64,
    /// The coverage buffer's per-cell depths.
    pub coverage: u64,
    /// Per-block frustum and visibility bits.
    pub visibility: u64,
}

impl DiagnosticMemory {
    /// Sum of the containers above. This is container capacity, **not** resident
    /// memory, and it deliberately excludes the parsed scene and any textures,
    /// which the diagnostic does not own.
    pub fn total(&self) -> u64 {
        self.cells + self.coverage + self.visibility
    }
}

/// One observation at a named point in the run.
#[derive(Debug, Clone, Copy)]
pub struct Checkpoint {
    pub name: &'static str,
    pub diagnostic: DiagnosticMemory,
    pub process: ProcessMemory,
    /// Wall-clock milliseconds since the run started.
    pub elapsed_ms: u64,
}

/// The bundle the report prints.
#[derive(Debug, Clone)]
pub struct MemoryReport {
    /// The configured `--max-cells` cap.
    pub max_cells: usize,
    /// The `Cell` allocation budget that cap implies: `max_cells * 24`.
    pub cell_budget_bytes: u64,
    pub checkpoints: Vec<Checkpoint>,
}

impl MemoryReport {
    pub fn new(max_cells: usize, checkpoints: Vec<Checkpoint>) -> Self {
        Self {
            max_cells,
            cell_budget_bytes: logical_bytes_of::<[u8; CELL_BYTES as usize]>(max_cells),
            checkpoints,
        }
    }

    /// The ratio of the process peak to the diagnostic's own logical capacity at
    /// the last checkpoint, when both are available. This is the number that
    /// says whether the diagnostic dominates the process; it is not a
    /// measurement of the diagnostic's cost.
    pub fn peak_to_diagnostic_ratio(&self) -> Option<f64> {
        let last = self.checkpoints.last()?;
        let peak = last.process.peak_bytes?;
        let own = last.diagnostic.total();
        if own == 0 {
            return None;
        }
        Some(peak as f64 / own as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logical_size_uses_capacity_not_length() {
        let mut values: Vec<u64> = Vec::with_capacity(64);
        values.push(1);
        assert_eq!(values.len(), 1, "the vec holds one element");
        assert_eq!(values.capacity(), 64, "but has room for 64");
        assert_eq!(logical_bytes_of::<u64>(values.capacity()), 512);
        assert_ne!(
            logical_bytes_of::<u64>(values.capacity()),
            logical_bytes_of::<u64>(values.len()),
            "the distinction is the point of this function"
        );
    }

    #[test]
    fn the_cell_budget_is_the_cap_times_the_cell_size() {
        let report = MemoryReport::new(DEFAULT_MAX_CELLS, Vec::new());
        assert_eq!(report.max_cells, 16_777_216);
        assert_eq!(report.cell_budget_bytes, 16_777_216 * 24);
        assert_eq!(
            report.cell_budget_bytes,
            384 * 1024 * 1024,
            "the default cap is exactly 384 MiB of Cell array"
        );
    }

    #[test]
    fn an_empty_diagnostic_is_not_charged_for_anything() {
        let memory = DiagnosticMemory::default();
        assert_eq!(memory.total(), 0);
    }

    #[test]
    fn a_missing_peak_yields_no_ratio_rather_than_a_substitute() {
        let report = MemoryReport::new(
            DEFAULT_MAX_CELLS,
            vec![Checkpoint {
                name: "empty",
                diagnostic: DiagnosticMemory::default(),
                process: ProcessMemory::unavailable("test"),
                elapsed_ms: 0,
            }],
        );
        assert_eq!(report.peak_to_diagnostic_ratio(), None);
    }

    #[test]
    fn the_platform_probe_reports_its_source_or_a_reason() {
        // On a supported platform the numbers must be present; on any other the
        // availability must carry a reason rather than a fabricated value.
        let memory = probe_process_memory();
        match memory.availability {
            Availability::Measured => {
                assert!(
                    memory.current_bytes.is_some(),
                    "measured without a current value"
                );
                assert!(!memory.source.is_empty());
            }
            Availability::Unavailable(reason) => {
                assert!(!reason.is_empty(), "an unavailable probe needs a reason");
                assert_eq!(memory.current_bytes, None);
                assert_eq!(memory.peak_bytes, None);
            }
        }
    }
}
