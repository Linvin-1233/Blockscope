use std::time::Instant;

// Keep setup visible separately from worker execution, including early errors.
// Disabled diagnostics do not read a clock or emit output.
pub(super) struct Stage {
    name: &'static str,
    started: Option<Instant>,
}

impl Stage {
    pub(super) fn new(enabled: bool, name: &'static str) -> Self {
        Self {
            name,
            started: enabled.then(Instant::now),
        }
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        if let Some(started) = self.started {
            eprintln!(
                "prepare timing: {} {:.6} s",
                self.name,
                started.elapsed().as_secs_f64()
            );
        }
    }
}
