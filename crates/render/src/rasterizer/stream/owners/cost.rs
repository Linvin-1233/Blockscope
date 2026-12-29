use super::{BlockCatalog, MaterialSnapshot, Scene, is_pure_fluid, needs_water_style};
use blockscope_mesh::{MeshBuildOptions, MeshLimits, estimate_mesh_quads};
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) struct Budget {
    limit: u64,
    steps: AtomicU64,
}

impl Budget {
    pub(super) fn new(
        scene: &Scene,
        snapshot: &MaterialSnapshot,
        limits: &MeshLimits,
        samples: u64,
        required: bool,
        large_grid: bool,
    ) -> Option<Self> {
        if required {
            return Some(Self::required());
        }
        let quota = limits.max_quads.min(limits.max_vertices / 4) as u64;
        let threshold = samples.div_ceil(2);
        let mut upper = 0u64;
        let mut unconditional = 0u64;
        for (state, &count) in &scene.statistics.blocks {
            if state.is_air() {
                continue;
            }
            let block = snapshot.resolve(state);
            let fluid = is_pure_fluid(state);
            let faces = &block.model.quads;
            let water = u64::from(fluid || needs_water_style(state)) * 6;
            upper = upper.saturating_add(count.saturating_mul(faces.len() as u64 + water));
            // Large palettes can be expensive to prepare a second time. Only
            // count guaranteed model faces when no later region can mask them.
            if scene.regions.len() == 1 && !fluid {
                let fixed = faces.iter().filter(|q| q.cullface.is_none()).count();
                unconditional = unconditional.saturating_add(count.saturating_mul(fixed as u64));
            }
        }
        let options = MeshBuildOptions::default();
        // Large grids also save whole pages, including enclosed cavities
        // with few exposed faces. Bound their traversal by the full work
        // estimate instead of using a sparse page sample as an admission test.
        let faces = if large_grid {
            upper
        } else if upper <= quota && upper < threshold {
            return None;
        } else if unconditional >= threshold || unconditional > quota {
            unconditional
        } else {
            // Use actual page meshing for partial coverage, same-state
            // neighbors, overlapping air, fluid corners and waterlogging.
            estimate_mesh_quads(scene, snapshot, limits, 8, 1, options).ok()?
        };
        if faces > quota {
            return Some(Self::required());
        }
        (large_grid || faces >= threshold).then(|| Self {
            limit: faces.saturating_mul(5),
            steps: AtomicU64::new(0),
        })
    }

    fn required() -> Self {
        Self {
            limit: u64::MAX,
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
        steps * u64::from(width) * u64::from(height) / 256 <= self.limit
    }

    // Charge whole rows/strips, never per worker. OR masks are discarded
    // completely on exhaustion, so scheduling cannot affect the result.
    pub(super) fn charge(&self, steps: u64) -> bool {
        self.steps.fetch_add(steps, Ordering::Relaxed) + steps <= self.limit
    }

    pub(super) fn exhausted(&self) -> bool {
        self.steps.load(Ordering::Relaxed) > self.limit
    }
}
