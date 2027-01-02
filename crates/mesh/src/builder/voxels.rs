use super::{PageInput, PageMesher};
use crate::{
    ResolvedBlock,
    page::{Cell, PaletteBlock},
};

struct Voxel<'a> {
    position: [i32; 3],
    block: &'a PaletteBlock,
    fluid: Option<(&'a ResolvedBlock, bool, u32, [f32; 4])>,
}

impl PageMesher<'_> {
    /// Canonical voxel IDs whose shared faces survive even in uniform regions.
    /// An ID can occur in more than one region palette.
    pub fn self_visible_states(&self) -> impl Iterator<Item = u32> + '_ {
        self.tables
            .regions
            .iter()
            .flatten()
            .filter_map(|block| (!block.culls_same_state).then_some(block.state_id))
    }

    /// Sorted world positions whose models are replaced. Keep their fluid
    /// layers and occupancy for face culling and ambient occlusion.
    pub fn suppressed_models(&self) -> &[[i64; 3]] {
        &self.tables.suppressed_models
    }

    /// Visit non-air blocks after region overlap resolution. Positions are
    /// world block coordinates, including completely enclosed blocks.
    /// A fluid layer includes its style, whether it replaces the model, and
    /// a bit for each exposed face in `FaceDirection::ALL` order.
    pub fn visit_voxels(
        &self,
        threads: u32,
        page_limit: usize,
        mut visit: impl FnMut(
            [i32; 3],
            u32,
            &ResolvedBlock,
            Option<(&ResolvedBlock, bool, u32, [f32; 4])>,
            &dyn Fn(usize) -> [u8; 4],
        ),
    ) -> Result<(), crate::MeshError> {
        // When the whole pass is dry and each page has a single owner, send
        // palette entries straight to the consumer, without per-page buffers.
        if page_limit != usize::MAX || !self.can_visit_directly() {
            return self.visit_selected_voxels(threads, page_limit, |_| true, visit);
        }
        let mut active = None;
        let mut palette = [None; 256];
        for origin in self.page_origins() {
            let region = self.view.regions_for_page(origin.map(|v| v >> 4))[0];
            if active != Some(region) {
                active = Some(region);
                palette.fill(None);
                for (slot, _) in self.scene.regions[region].used_palette() {
                    let cell = Cell {
                        region: region as u32,
                        palette: slot as u32,
                    };
                    palette[slot] = self.tables.block(cell).filter(|b| !b.is_air);
                }
            }
            self.packed_page(region, origin, |p, slot| {
                if let Some(b) = palette[slot as usize] {
                    visit(p, b.state_id, &b.block, None, &|i| b.quad_cache[i].probes);
                }
                true
            });
        }
        Ok(())
    }

    fn can_visit_directly(&self) -> bool {
        self.scene.regions.iter().enumerate().all(|(region, r)| {
            r.states.bits() <= 8
                && r.used_palette().all(|(slot, _)| {
                    let cell = Cell {
                        region: region as u32,
                        palette: slot as u32,
                    };
                    self.tables.block(cell).is_some_and(|b| b.fluid.is_none())
                })
        }) && self
            .view
            .page_keys()
            .all(|p| self.view.regions_for_page(p).len() == 1)
    }

    fn packed_page(
        &self,
        region: usize,
        origin: [i32; 3],
        mut visit: impl FnMut([i32; 3], u32) -> bool,
    ) -> bool {
        let r = &self.scene.regions[region];

        // Preserve page/Y/Z/X order, including partial boundary pages.
        let [xs, ys, zs] = [0, 1, 2].map(|a| {
            let start = i64::from(origin[a]) - r.origin[a];
            start.max(0) as u64..(start + 16).min(i64::from(r.size[a])) as u64
        });
        let [w, _, d] = r.size.map(u64::from);
        let bits = u64::from(r.states.bits());
        let mask = (1 << bits) - 1;
        for y in ys {
            let py = (r.origin[1] + y as i64) as i32;
            for z in zs.clone() {
                let pz = (r.origin[2] + z as i64) as i32;
                let row = (y * d + z) * w;
                // Decode a sliding 64-bit window. Fetch
                // the high word only when a live ID crosses the boundary.
                let span = 64 / bits;
                for x in xs.clone().step_by(span as usize) {
                    let n = (xs.end - x).min(span);
                    let bit = (row + x) * bits;
                    let at = (bit / 64) as usize;
                    let shift = bit % 64;
                    let mut ids = (r.states.word(at) as u64) >> shift;
                    if shift + n * bits > 64 {
                        ids |= (r.states.word(at + 1) as u64) << (64 - shift);
                    }
                    let px = (r.origin[0] + x as i64) as i32;
                    for dx in 0..n {
                        let palette = (ids & mask) as u32;
                        ids >>= bits;
                        if !visit([px + dx as i32, py, pz], palette) {
                            return false;
                        }
                    }
                }
            }
        }
        true
    }

    /// Restrict owners to selected pages. Neighbour probes still use the full scene.
    pub fn visit_selected_voxels(
        &self,
        threads: u32,
        page_limit: usize,
        include: impl Fn([i32; 3]) -> bool,
        mut visit: impl FnMut(
            [i32; 3],
            u32,
            &ResolvedBlock,
            Option<(&ResolvedBlock, bool, u32, [f32; 4])>,
            &dyn Fn(usize) -> [u8; 4],
        ),
    ) -> Result<(), crate::MeshError> {
        // Only the consumer assigns model and auxiliary addresses. Each
        // producer can have at most one completed page in flight.
        let origins: Vec<_> = self
            .page_origins()
            .filter(|&p| include(p))
            .take(page_limit)
            .collect();
        let lanes = super::worker_count(threads, origins.len().min(12));
        let mut consume = |page: Vec<Voxel<'_>>| {
            for v in page {
                visit(
                    v.position,
                    v.block.state_id,
                    &v.block.block,
                    v.fluid,
                    &|i| v.block.quad_cache[i].probes,
                );
            }
        };
        if lanes <= 1 {
            for origin in origins {
                consume(self.voxels(origin));
            }
            return Ok(());
        }
        std::thread::scope(|scope| {
            let mut receivers = Vec::with_capacity(lanes);
            for lane in 0..lanes {
                let (send, receive) = std::sync::mpsc::sync_channel(0);
                let origins = &origins;
                std::thread::Builder::new()
                    .spawn_scoped(scope, move || {
                        for &origin in origins.iter().skip(lane).step_by(lanes) {
                            if send.send(self.voxels(origin)).is_err() {
                                break;
                            }
                        }
                    })
                    .map_err(|_| crate::MeshError::limit("cannot start voxel worker"))?;
                receivers.push(receive);
            }
            for i in 0..origins.len() {
                consume(
                    receivers[i % lanes]
                        .recv()
                        .map_err(|_| crate::MeshError::limit("voxel worker stopped"))?,
                );
            }
            Ok(())
        })
    }

    fn voxels(&self, origin: [i32; 3]) -> Vec<Voxel<'_>> {
        let mut result = Vec::with_capacity(4096);
        // Only overlapping owners and fluid probes need the halo.
        if let &[region] = self.view.regions_for_page(origin.map(|v| v >> 4))
            && self.packed_page(region, origin, |position, palette| {
                let cell = Cell {
                    region: region as u32,
                    palette,
                };
                if let Some(block) = self.tables.block(cell)
                    && !block.is_air
                {
                    if block.fluid.is_some() {
                        return false;
                    }
                    result.push(Voxel {
                        position,
                        block,
                        fluid: None,
                    });
                }
                true
            })
        {
            return result;
        }
        result.clear();
        let input = PageInput::new(self.scene, &self.view, &self.tables, origin);
        let grid = input.rows(0..16).grid;
        for y in 0..16 {
            for z in 0..16 {
                for x in 0..16 {
                    let cell = grid.get([x + 1, y + 1, z + 1]);
                    if let Some(block) = self.tables.block(cell)
                        && !block.is_air
                    {
                        let pos = [x, y, z];
                        let fluid = block.fluid.map(|fluid| {
                            let style = if block.waterlogged {
                                self.tables.water_style().expect("waterlogged material")
                            } else {
                                &block.block
                            };
                            let index = crate::page::PageGrid::local_index(pos.map(|v| v + 1));
                            let visible =
                                super::fluid::visible_faces(grid, &self.tables, index, fluid);
                            let mask = visible
                                .into_iter()
                                .enumerate()
                                .fold(0, |mask, (i, yes)| mask | (u32::from(yes) << i));
                            let heights = if visible[1] {
                                super::fluid::heights(grid, &self.tables, index, fluid)
                            } else {
                                [1.; 4]
                            };
                            (style, !block.waterlogged, mask, heights)
                        });
                        result.push(Voxel {
                            position: std::array::from_fn(|a| origin[a] + pos[a] as i32),
                            block,
                            fluid,
                        });
                    }
                }
            }
        }
        result
    }
}
