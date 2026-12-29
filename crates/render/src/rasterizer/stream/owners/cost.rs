use super::{BlockCatalog, MaterialSnapshot, Scene, is_pure_fluid};
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) struct Budget {
    limit: u64,
    steps: AtomicU64,
}

impl Budget {
    pub(super) fn new(
        scene: &Scene,
        snapshot: &MaterialSnapshot,
        samples: u64,
        required: bool,
        workers: &blockscope_parallel::Workers,
    ) -> Option<Self> {
        if required {
            return Some(Self::required());
        }
        // Scene construction reports every overlap (including a summary
        // when truncated). Disjoint regions lose no histogram entries.
        let extra = if scene.regions.len() > 1
            && scene
                .diagnostics
                .iter()
                .any(|d| d.code == blockscope_scene::DiagnosticCode::RegionOverlap)
        {
            scene.statistics.volume - scene.regions.iter().map(|r| r.volume()).max()?
        } else {
            0
        };
        let credit = |(state, &count): (&blockscope_scene::BlockStateKey, &u64)| {
            if state.is_air() || is_pure_fluid(state) {
                return 0;
            }
            let block = snapshot.resolve(state);
            // Cap each owner's contribution so a handful of elaborate
            // models cannot pay for allocating and scanning a huge grid.
            let faces = block
                .model
                .quads
                .iter()
                .filter(|q| q.cullface.is_none())
                .take(32)
                .count();
            count.saturating_mul(faces as u64)
        };
        // Resolve large palettes in parallel, keeping the same integer sum.
        // Bound the temporary reference array even for generated palettes.
        let blocks = &scene.statistics.blocks;
        let fixed = if (1024..=32768).contains(&blocks.len()) {
            let entries: Vec<_> = blocks.iter().collect();
            workers
                .map(entries.chunks(128).collect(), |_, chunk| {
                    chunk
                        .iter()
                        .copied()
                        .map(credit)
                        .fold(0, u64::saturating_add)
                })
                .into_iter()
                .fold(0, u64::saturating_add)
        } else {
            blocks.iter().map(credit).fold(0, u64::saturating_add)
        };
        let fixed = fixed.saturating_sub(extra.saturating_mul(32));
        (fixed >= samples && fixed / 4 >= scene.statistics.volume)
            .then(|| Self::limited(fixed.saturating_mul(5)))
    }

    fn required() -> Self {
        Self::limited(u64::MAX)
    }

    pub(super) fn limited(limit: u64) -> Self {
        Self {
            limit,
            steps: AtomicU64::new(0),
        }
    }

    pub(super) fn probe(
        &self,
        width: u32,
        height: u32,
        mut trace: impl FnMut([f64; 2]) -> u64,
    ) -> bool {
        if self.limit == u64::MAX {
            return true;
        }
        let mut steps = 0;
        for y in 0..16 {
            for x in 0..16 {
                let xy = [
                    ((2 * x + 1) * width / 32).min(width - 1),
                    ((2 * y + 1) * height / 32).min(height - 1),
                ];
                steps += trace(xy.map(|v| f64::from(v) + 0.5));
            }
        }
        self.charge(steps) && steps * u64::from(width) * u64::from(height) / 256 <= self.limit
    }

    // Charge consecutive groups of rays. Partial results are discarded
    // completely on exhaustion, so scheduling cannot affect the result.
    pub(super) fn charge(&self, steps: u64) -> bool {
        self.limit == u64::MAX
            || self.steps.fetch_add(steps, Ordering::Relaxed) + steps <= self.limit
    }

    pub(super) fn exhausted(&self) -> bool {
        self.steps.load(Ordering::Relaxed) > self.limit
    }
}
