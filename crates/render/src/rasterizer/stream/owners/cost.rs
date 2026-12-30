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
            return Some(Self::limited(u64::MAX));
        }
        // A complete census, never an extrapolation from selected pages.
        // The uncullable part pays even in a uniform volume. For the rest,
        // count changes of packed state bits, capped by possible interfaces.
        let stats = &scene.statistics;
        let credit = |(state, &count): (&blockscope_scene::BlockStateKey, &u64)| {
            if state.is_air() || is_pure_fluid(state) {
                return (0, 0);
            }
            let block = snapshot.resolve(state);
            let open = !block.occludes() || super::needs_water_style(state);
            let faces = block
                .model
                .quads
                .iter()
                .filter(|q| q.cullface.is_none())
                .take(32)
                .count();
            (
                count.saturating_mul(faces as u64),
                if open { count } else { 0 },
            )
        };
        let add = |(a, b): (u64, u64), (c, d)| (a.saturating_add(c), b + d);
        let blocks = &stats.blocks;
        let (fixed, open) = if (1024..=32768).contains(&blocks.len()) {
            let entries: Vec<_> = blocks.iter().collect();
            workers
                .map(entries.chunks(128).collect(), |_, chunk| {
                    chunk.iter().copied().map(credit).fold((0, 0), add)
                })
                .into_iter()
                .fold((0, stats.air), add)
        } else {
            blocks.iter().map(credit).fold((0, stats.air), add)
        };
        // Overwritten cells can erase all their faces and both transitions.
        let overlap = if scene.regions.len() > 1
            && scene
                .diagnostics
                .iter()
                .any(|d| d.code == blockscope_scene::DiagnosticCode::RegionOverlap)
        {
            stats.volume - scene.regions.iter().map(|r| r.volume()).max()?
        } else {
            0
        };
        let fixed = fixed.saturating_sub(32u64.saturating_mul(overlap));
        let minimum = samples.div_ceil(8).max(262_144).max(stats.non_air / 4);
        if fixed >= minimum.max(samples) {
            return Some(Self::limited(fixed.saturating_mul(12)));
        }
        let cap = open.min(stats.non_air);
        if fixed.saturating_add(cap.saturating_mul(6)) < minimum {
            return None;
        }
        let mut changes = 0u64;
        for r in &scene.regions {
            // Compare only bits present in the same word. Each varying
            // adjacent pair can account for at most `bits` changes. This
            // measures variation, not visibility or emitted faces.
            let bits = r.states.bits();
            let (words, repeats) = r.states.word_pattern();
            let stride = words.len().div_ceil(128).max(32768);
            let count = |chunk: &[i64]| {
                chunk
                    .iter()
                    .map(|&w| {
                        let w = w as u64;
                        u64::from(((w ^ (w << bits)) >> bits).count_ones())
                    })
                    .sum::<u64>()
            };
            let flips = if words.len() > stride {
                workers
                    .map(words.chunks(stride).collect(), |_, chunk| count(chunk))
                    .into_iter()
                    .sum()
            } else {
                count(words)
            };
            changes += flips * repeats as u64 / u64::from(bits);
        }
        let interfaces = changes.saturating_sub(overlap.saturating_mul(2)).min(cap);
        let work = fixed.saturating_add(interfaces.saturating_mul(6));
        (work >= minimum).then(|| Self::limited(work.saturating_mul(12)))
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
        // Base-two radical inverse avoids repeatedly hitting identical
        // columns of a periodic scene. Probes mark real sample centers.
        for i in 0..1024u32 {
            let x = (2 * i + 1) * width / 2048;
            let y = (u64::from(i.reverse_bits()) * u64::from(height)) >> 32;
            steps += trace([f64::from(x) + 0.5, y as f64 + 0.5]);
        }
        self.charge(steps) && steps * u64::from(width) * u64::from(height) / 1024 <= self.limit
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
