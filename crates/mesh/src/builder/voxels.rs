use super::{PageInput, PageMesher};
use crate::{ResolvedBlock, page::PaletteBlock};

struct Voxel<'a> {
    position: [i32; 3],
    block: &'a PaletteBlock,
    fluid: Option<(&'a ResolvedBlock, bool, u32, [f32; 4])>,
}

impl PageMesher<'_> {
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
        visit: impl FnMut(
            [i32; 3],
            u32,
            &ResolvedBlock,
            Option<(&ResolvedBlock, bool, u32, [f32; 4])>,
            &dyn Fn(usize) -> [u8; 4],
        ),
    ) -> Result<(), crate::MeshError> {
        self.visit_selected_voxels(threads, page_limit, |_| true, visit)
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
