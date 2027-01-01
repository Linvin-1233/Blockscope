//! Single-cell surface access shared by meshing and ray traversal.
use super::*;
use crate::page::{CachedQuad, Cell};

#[derive(Clone, Copy)]
pub(super) struct ModelFace {
    local: [u8; 3],
    index: u32,
}

impl ModelFace {
    pub(super) fn load(self, grid: &PageGrid, tables: &PaletteTables) -> PendingQuad {
        let local = self.local.map(usize::from);
        let block = tables.block(grid.get(local)).expect("emitted model cell");
        let quad = &block.block.model.quads[self.index as usize];
        let cached = &block.quad_cache[self.index as usize];
        PendingQuad {
            vertices: model_vertices(quad, cached, local.map(|v| (v - 1) as f32)),
            normal: quad.normal,
            color: model_color(block, quad),
            ao: cached.ao(grid, PageGrid::local_index(local)),
            texture: quad.texture,
            layer: quad.layer.unwrap_or(block.block.layer),
            shade: quad.shade,
        }
    }
}

fn model_color(block: &PaletteBlock, quad: &ModelQuad) -> [u8; 4] {
    if quad.texture == NO_TEXTURE {
        block.block.color.to_array()
    } else {
        quad.tint.to_array()
    }
}

fn model_vertices(quad: &ModelQuad, cached: &CachedQuad, local: [f32; 3]) -> [Vertex; 4] {
    std::array::from_fn(|index| Vertex {
        position: std::array::from_fn(|axis| local[axis] + quad.vertices[index][axis] / 16.0),
        uv: cached.uvs[index],
    })
}

pub(super) fn emit_cell(
    page: &mut PageBuild,
    grid: &PageGrid,
    tables: &PaletteTables,
    local: [usize; 3],
    mode: PageMode,
    pending: &mut Option<GreedyPage<ModelFace>>,
    structured: bool,
) -> Result<(), MeshError> {
    let cell = grid.get(local);
    let Some(palette_block) = tables.block(cell) else {
        return Ok(());
    };
    let local_index = PageGrid::local_index(local);

    page.statistics.blocks_visited += 1;
    if palette_block.is_air {
        return Ok(());
    }

    page.statistics.blocks_rendered += 1;
    if !palette_block.block.known {
        page.statistics.unknown_blocks += 1;
    }

    if grid.enclosed(local_index, palette_block) {
        return Ok(());
    }

    let local_position = local.map(|v| (v - 1) as f32);

    if let Some(fluid) = palette_block.fluid {
        let style = if palette_block.waterlogged {
            tables
                .water_style()
                .expect("waterlogged blocks require a water style")
        } else {
            &palette_block.block
        };
        let stored_quads = page.quads.len() + pending.as_ref().map_or(0, GreedyPage::minimum_quads);
        fluid::emit_fluid_block(
            page,
            grid,
            tables,
            local_index,
            local_position,
            style,
            fluid,
            mode,
            stored_quads,
        )?;
        if !palette_block.waterlogged {
            return Ok(());
        }
    }

    // The original cell remains in the grid for culling, AO and fluid shaping.
    // Waterlogged layers above are still emitted; only the shared base model
    // (and its structured instance) is replaced by supplemental geometry.
    if tables.suppresses_model(page.origin, local) {
        return Ok(());
    }

    // Structured builds collect the per-instance view of this
    // block alongside the quads: which model quads survived
    // face culling and the AO each one received. Fluid blocks
    // never reach here because their geometry is synthesised
    // from the neighbourhood rather than the shared model.
    let mut visible_quads: Vec<u8> = Vec::new();
    let mut instance_ao: Vec<[u8; 4]> = Vec::new();
    let collecting = structured && mode != PageMode::Count;
    let quad_start = page.quads.len() as u32;
    let mut emit =
        |quad_index: usize, model_quad: &ModelQuad, cached: &CachedQuad| -> Result<(), MeshError> {
            if should_cull(grid, tables, local_index, palette_block, model_quad) {
                return Ok(());
            }

            let layer = model_quad.layer.unwrap_or(palette_block.block.layer);
            page.statistics.add_quad(layer);
            if mode == PageMode::Count || cached.skip {
                return Ok(());
            }
            if let Some(pending) = pending {
                let face = ModelFace {
                    local: local.map(|v| v as u8),
                    index: u32::try_from(quad_index)
                        .map_err(|_| MeshError::limit("model quad index overflow"))?,
                };
                pending.push(face, &face.load(grid, tables), |minimum| {
                    mode.check_stream_quads(page.quads.len() + minimum, page.origin)
                })?;
                return Ok(());
            }
            mode.check_stream_quads(page.quads.len() + 1, page.origin)?;
            let color = model_color(palette_block, model_quad);
            let ao = cached.ao(grid, local_index);
            if collecting {
                visible_quads.push(quad_index as u8);
                instance_ao.push(ao);
            }
            if let Some(face) = cached.grid
                && page.position_packing == PositionPacking::Exact
            {
                let origin = local.map(|i| (i as i16 - 1) * 16);
                let positions = face
                    .corners
                    .map(|p| std::array::from_fn(|axis| origin[axis] + i16::from(p[axis])));
                push_quad(
                    &mut page.quads,
                    Quad {
                        positions: crate::QuadPositions::Grid {
                            scale: 16,
                            positions,
                        },
                        normal: crate::mesh::QuadNormal::Axis(face.normal),
                        uvs: cached.uvs,
                        color,
                        ao,
                        texture: model_quad.texture,
                        layer,
                        shade: model_quad.shade,
                        billboard: crate::BillboardMode::None,
                    },
                );
                return Ok(());
            }
            push_quad(
                &mut page.quads,
                Quad::new_with_packing(
                    model_vertices(model_quad, cached, local_position),
                    model_quad.normal,
                    color,
                    ao,
                    model_quad.texture,
                    layer,
                    model_quad.shade,
                    &mut page.float_positions,
                    &mut page.float_normals,
                    page.position_packing,
                ),
            );
            Ok(())
        };
    let quads = &palette_block.block.model.quads;
    let mut mask = grid.face_mask(local_index);
    if mask == u64::MAX || quads.len() > 64 {
        for (i, (quad, cached)) in quads.iter().zip(&palette_block.quad_cache).enumerate() {
            emit(i, quad, cached)?;
        }
    } else {
        // Low bits first preserves the same tie and blend order as replay.
        while mask != 0 {
            let i = mask.trailing_zeros() as usize;
            if i >= quads.len() {
                break;
            }
            emit(i, &quads[i], &palette_block.quad_cache[i])?;
            mask &= mask - 1;
        }
    }

    if collecting && !visible_quads.is_empty() {
        let quad_end = page.quads.len() as u32;
        debug_assert_eq!(
            (quad_end - quad_start) as usize,
            visible_quads.len(),
            "one page quad per visible model quad in structured mode"
        );
        page.instances.push(BlockInstance {
            position: local.map(|v| (v - 1) as i32),
            state_id: palette_block.state_id,
            visible_quads,
            ao: instance_ao,
            quad_range: (quad_start, quad_end),
        });
    }
    Ok(())
}

/// Resolved models and neighborhood rules. No scene mesh is retained.
pub struct SurfaceCatalog {
    tables: PaletteTables,
    max_faces: usize,
}

pub struct SurfaceScratch {
    grid: PageGrid,
    page: PageBuild,
}

impl SurfaceCatalog {
    /// Charge each cache allocation before reserving it. The second return
    /// value is the size of temporary key storage released at return.
    pub fn try_new(
        scene: &Scene,
        catalog: &dyn BlockCatalog,
        charge: impl FnMut(usize) -> Result<(), MeshError>,
    ) -> Result<(Self, usize), MeshError> {
        let (tables, temp) = PaletteTables::try_surfaces(scene, catalog, charge)?;
        let max_faces = tables.max_faces();
        Ok((Self { tables, max_faces }, temp))
    }
    pub fn new(scene: &Scene, catalog: &dyn BlockCatalog) -> Self {
        let tables = PaletteTables::new(scene, catalog);
        let max_faces = tables.max_faces();
        Self { tables, max_faces }
    }
    pub fn bytes(&self) -> usize {
        self.tables.bytes()
    }
    pub fn scratch_bytes(&self) -> usize {
        PageGrid::bytes()
            + self.max_faces
                * (size_of::<Quad>() + size_of::<[[f32; 3]; 4]>() + size_of::<[f32; 3]>())
    }
    pub fn scratch(&self) -> Result<SurfaceScratch, MeshError> {
        fn allocate<T>(n: usize) -> Result<Vec<T>, MeshError> {
            let mut v = Vec::new();
            v.try_reserve_exact(n)
                .map_err(|_| MeshError::limit("cell surface allocation failed"))?;
            Ok(v)
        }
        Ok(SurfaceScratch {
            grid: PageGrid::try_empty()?,
            page: PageBuild {
                origin: [0; 3],
                quads: allocate(self.max_faces)?,
                float_positions: allocate(self.max_faces)?,
                float_normals: allocate(self.max_faces)?,
                position_packing: PositionPacking::Exact,
                statistics: Default::default(),
                instances: vec![],
            },
        })
    }
}

impl SurfaceScratch {
    /// The returned positions remain relative to the owning 16-block page.
    pub fn faces(
        &mut self,
        catalog: &SurfaceCatalog,
        world: [i32; 3],
        mut lookup: impl FnMut([i32; 3]) -> Option<[u32; 2]>,
    ) -> impl Iterator<Item = (&Quad, [[f32; 3]; 4], [f32; 3])> {
        let origin = world.map(|p| p.div_euclid(16) * 16);
        let local = world.map(|p| p.rem_euclid(16));
        self.faces_in_page(catalog, origin, local, move |neighbor| {
            lookup(std::array::from_fn(|i| origin[i] + neighbor[i]))
        })
    }

    /// `origin` is in world space; `local` and the lookup positions are page-relative.
    pub(super) fn faces_in_page(
        &mut self,
        catalog: &SurfaceCatalog,
        origin: [i32; 3],
        local: [i32; 3],
        lookup: impl FnMut([i32; 3]) -> Option<[u32; 2]>,
    ) -> impl Iterator<Item = (&Quad, [[f32; 3]; 4], [f32; 3])> {
        self.prepare(catalog, origin, local, lookup);
        emit_cell(
            &mut self.page,
            &self.grid,
            &catalog.tables,
            local.map(|p| (p + 1) as usize),
            PageMode::Build,
            &mut None,
            false,
        )
        .expect("unbounded cell surface");
        self.quads()
    }

    /// Only the water layer, for callers submitting the model independently.
    pub fn water_layer(
        &mut self,
        catalog: &SurfaceCatalog,
        world: [i32; 3],
        mut lookup: impl FnMut([i32; 3]) -> Option<[u32; 2]>,
    ) -> impl Iterator<Item = (&Quad, [[f32; 3]; 4], [f32; 3])> {
        let origin = world.map(|p| p.div_euclid(16) * 16);
        let local = world.map(|p| p.rem_euclid(16));
        self.prepare(catalog, origin, local, |neighbor| {
            lookup(std::array::from_fn(|i| origin[i] + neighbor[i]))
        });
        let cell = local.map(|p| (p + 1) as usize);
        let tables = &catalog.tables;
        if let Some(block) = tables.block(self.grid.get(cell)).filter(|b| b.waterlogged) {
            fluid::emit_fluid_block(
                &mut self.page,
                &self.grid,
                tables,
                PageGrid::local_index(cell),
                local.map(|v| v as f32),
                tables.water_style().unwrap(),
                block.fluid.unwrap(),
                PageMode::Build,
                0,
            )
            .expect("unbounded water layer");
        }
        self.quads()
    }

    fn prepare(
        &mut self,
        catalog: &SurfaceCatalog,
        origin: [i32; 3],
        local: [i32; 3],
        mut lookup: impl FnMut([i32; 3]) -> Option<[u32; 2]>,
    ) {
        let page = &mut self.page;
        page.quads.clear();
        page.float_positions.clear();
        page.float_normals.clear();
        page.statistics = Default::default();
        page.origin = origin;
        self.grid.reset_count();
        for y in -1..=1 {
            for z in -1..=1 {
                for x in -1..=1 {
                    let d = [x, y, z];
                    let p = std::array::from_fn(|i| local[i] + d[i]);
                    let cell =
                        lookup(p).map_or(Cell::EMPTY, |[region, palette]| Cell { region, palette });
                    self.grid
                        .set(p.map(|p| (p + 1) as usize), cell, &catalog.tables);
                }
            }
        }
    }

    fn quads(&self) -> impl Iterator<Item = (&Quad, [[f32; 3]; 4], [f32; 3])> {
        let page = &self.page;
        page.quads.iter().map(|q| {
            (
                q,
                q.positions_with(&page.float_positions),
                q.normal_with(&page.float_normals),
            )
        })
    }
}
