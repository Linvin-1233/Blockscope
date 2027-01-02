//! Page-local block cache for the mesh builder.
//!
//! A page covers 16x16x16 blocks. Culling and ambient occlusion ask about the
//! same block and its neighbours several times per model quad, so resolving
//! every query through the scene region index and the material catalog makes
//! those lookups dominate meshing time. This module resolves a page plus a
//! one-block border once and then serves the inner loop from an array.

use crate::catalog::{BlockCatalog, ResolvedBlock};
use crate::encode_uv;
use crate::model::FaceDirection;
use crate::shape::{self, FluidState};
use crate::view::{SceneBlockView, region_palette_id};
use blockscope_scene::{BlockStateKey, Scene};
use std::collections::HashMap;

mod interior;

const PAGE: usize = 16;
const GRID: usize = PAGE + 2;

/// Visibility of block owners only. A rejected page can still supply
/// neighbors when the mesh builder constructs a different page.
pub trait OwnerFilter: Sync {
    /// Optional packed decisions for a complete 16³ page, one X row per (Y,Z).
    fn rows(&self, _origin: [i32; 3]) -> Option<[u16; 256]> {
        None
    }
    /// Candidate rows still requiring palette-dependent model face tests.
    fn candidates(&self, _origin: [i32; 3]) -> Option<[u16; 256]> {
        None
    }
    /// Bits for retained model faces, or all ones for unrestricted models.
    fn faces(&self, position: [i64; 3], region: usize, palette: usize) -> u32 {
        if self.visible(position, region, palette) {
            u32::MAX
        } else {
            0
        }
    }
    /// Extended masks for models with up to 64 faces. A partial legacy
    /// mask never restricted models with more than 32 faces.
    fn model_faces(&self, position: [i64; 3], region: usize, palette: usize, count: usize) -> u64 {
        match self.faces(position, region, palette) {
            0 => 0,
            mask if count <= 32 && mask != u32::MAX => u64::from(mask),
            _ => u64::MAX,
        }
    }
    fn visible(&self, position: [i64; 3], region: usize, palette: usize) -> bool;
    fn page_visible(&self, _origin: [i32; 3], _regions: &[usize]) -> bool {
        true
    }
}

impl<F: Fn([i64; 3]) -> bool + Sync> OwnerFilter for F {
    fn visible(&self, position: [i64; 3], _: usize, _: usize) -> bool {
        self(position)
    }
}

/// A block reference stored in a page grid: a region index and a palette id.
#[derive(Clone, Copy)]
pub(crate) struct Cell {
    pub(crate) region: u32,
    pub(crate) palette: u32,
}

impl Cell {
    pub(crate) const EMPTY: Self = Self {
        region: u32::MAX,
        palette: 0,
    };

    pub(crate) const fn is_empty(self) -> bool {
        self.region == u32::MAX
    }
}

/// Per-model-quad values that do not depend on the block position.
///
/// Reuse vertex packing and the AO stencil as well as texture coordinates.
#[derive(Clone, Copy)]
pub(crate) struct CachedQuad {
    pub(crate) uvs: [[i16; 2]; 4],
    pub(crate) grid: Option<GridFace>,
    pub(crate) probes: [u8; 4],
    pub(crate) skip: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct GridFace {
    pub(crate) corners: [[i8; 3]; 4],
    pub(crate) normal: [i8; 3],
}

impl GridFace {
    fn new(model: &crate::model::ModelQuad) -> Option<Self> {
        let normal = crate::mesh::axis_normal(model.normal)?;
        // Signed model units allow overhangs. Integer translation by at most
        // 15 blocks still fits i16 and is exact in the original f32 arithmetic.
        let corners = model.vertices.map(|p| p.map(|x| x as i8));
        (corners.map(|p| p.map(f32::from)) == model.vertices).then_some(Self { corners, normal })
    }
}

const LIT: u8 = 24;

// Each direction has four possible pairs of tangential signs. Map them to
// flat neighbour offsets once, rather than rebuilding three vectors per vertex.
const AO_OFFSETS: [[isize; 3]; 24] = {
    let mut offsets = [[0; 3]; 24];
    let mut i = 0;
    while i < 24 {
        let face = FaceDirection::ALL[i / 4];
        let (u, v) = face.tangents();
        let stride = [1, (GRID * GRID) as isize, GRID as isize];
        let du = if i & 1 == 0 { -stride[u] } else { stride[u] };
        let dv = if i & 2 == 0 { -stride[v] } else { stride[v] };
        let n = PageGrid::face_delta(face);
        offsets[i] = [n + du, n + dv, n + du + dv];
        i += 1;
    }
    offsets
};

impl ResolvedBlock {
    /// Face corner probes used by both page meshes and palette-only navigation.
    pub fn ao_probes(&self, index: usize) -> [u8; 4] {
        if self.model.ambient_occlusion {
            CachedQuad::probes(&self.model.quads[index])
        } else {
            [LIT; 4]
        }
    }
}

impl CachedQuad {
    fn probes(q: &crate::model::ModelQuad) -> [u8; 4] {
        let Some(face) = q.cullface else {
            return [LIT; 4];
        };
        let (u, v) = face.tangents();
        q.vertices.map(|p| {
            if (p[u] == 0.0 || p[u] == 16.0) && (p[v] == 0.0 || p[v] == 16.0) {
                4 * face as u8 + u8::from(p[u] == 16.0) + 2 * u8::from(p[v] == 16.0)
            } else {
                LIT
            }
        })
    }

    pub(crate) fn ao(&self, grid: &PageGrid, index: usize) -> [u8; 4] {
        if self.probes == [LIT; 4] {
            return [3; 4];
        }
        self.probes.map(|probe| {
            let Some(deltas) = AO_OFFSETS.get(probe as usize) else {
                return 3;
            };
            let [a, b, c] = deltas.map(|d| grid.occludes_index(index.wrapping_add_signed(d)));
            if a && b {
                0
            } else {
                3 - a as u8 - b as u8 - c as u8
            }
        })
    }
}

/// One region palette entry after material resolution.
pub(crate) struct PaletteBlock {
    pub(crate) block: ResolvedBlock,
    pub(crate) quad_cache: Vec<CachedQuad>,
    /// Faces that can allocate storage before neighbor culling and merging.
    stream_faces: usize,
    /// Original region-local slot; only referenced slots have a cache entry.
    slot: u32,
    /// Canonical state id shared by equal states in every region.
    pub(crate) state_id: u32,
    pub(crate) is_air: bool,
    pub(crate) occludes: bool,
    pub(crate) is_end_gateway: bool,
    /// True when every model quad has a cullface, so an occluded neighbourhood
    /// removes the whole model without visiting its faces.
    pub(crate) all_quads_cullable: bool,
    /// Fluid shape for a pure fluid or the water layer of a waterlogged block.
    pub(crate) fluid: Option<FluidState>,
    /// Waterlogged blocks keep their own model and add a shaped water layer.
    pub(crate) waterlogged: bool,
}

fn stream_faces(model_faces: usize, fluid: Option<FluidState>, waterlogged: bool) -> usize {
    match (fluid, waterlogged) {
        (None, _) => model_faces,
        (Some(_), true) => model_faces + 6,
        (Some(_), false) => 6,
    }
}

/// Resolved palettes for every region in the scene.
pub(crate) struct PaletteTables {
    regions: Vec<Vec<PaletteBlock>>,
    water_style: Option<ResolvedBlock>,
    /// Every distinct state in canonical id order with its block name, model,
    /// and palette colour. The colour is what untextured quads render with;
    /// the model's own tint is only a fallback for textured quads.
    state_models: Option<Vec<StateModel>>,
    /// Position-dependent model submission cannot be folded into shared state
    /// models. Keep a sparse snapshot so detached page/surface caches preserve
    /// it without borrowing the original catalog.
    pub(crate) suppressed_models: Vec<[i64; 3]>,
}

/// One resolved state for the structured state table.
pub(crate) struct StateModel {
    pub(crate) name: String,
    pub(crate) model: std::sync::Arc<crate::model::BlockModel>,
    pub(crate) color: crate::color::Rgba,
}

fn prepare_block(
    slot: usize,
    state: &BlockStateKey,
    state_id: u32,
    block: ResolvedBlock,
    mut quad_cache: Vec<CachedQuad>,
) -> PaletteBlock {
    let is_air = state.is_air();
    let occludes = block.occludes();
    let all_quads_cullable = !block.model.quads.is_empty()
        && block.model.quads.iter().all(|quad| quad.cullface.is_some());
    let pure_fluid = shape::fluid_state(state);
    let waterlogged = pure_fluid.is_none() && !occludes && shape::waterlogged(state);
    let fluid = pure_fluid.or_else(|| {
        if waterlogged {
            shape::waterlogged_fluid(state)
        } else {
            None
        }
    });

    quad_cache.extend(
        block
            .model
            .quads
            .iter()
            .enumerate()
            .map(|(i, q)| CachedQuad {
                skip: false,
                uvs: q.uv.map(encode_uv),
                grid: GridFace::new(q),
                probes: block.ao_probes(i),
            }),
    );
    debug_assert_eq!(quad_cache.len(), block.model.quads.len());

    PaletteBlock {
        block,
        stream_faces: stream_faces(quad_cache.len(), fluid, waterlogged),
        quad_cache,
        slot: slot as u32,
        state_id,
        is_air,
        occludes,
        is_end_gateway: shape::EndPortalSurface::from_state(state)
            == Some(shape::EndPortalSurface::Gateway),
        all_quads_cullable,
        fluid,
        waterlogged,
    }
}

fn cache_vec<T>(
    n: usize,
    charge: &mut impl FnMut(usize) -> Result<(), crate::MeshError>,
) -> Result<Vec<T>, crate::MeshError> {
    let err = || crate::MeshError::limit("model cache allocation failed");
    let bytes = n.checked_mul(size_of::<T>()).ok_or_else(err)?;
    charge(bytes)?;
    let mut v = Vec::new();
    v.try_reserve_exact(n).map_err(|_| err())?;
    charge((v.capacity() - n) * size_of::<T>())?;
    Ok(v)
}

fn collect_model_suppression<C: BlockCatalog + ?Sized>(
    scene: &Scene,
    catalog: &C,
    charge: &mut impl FnMut(usize) -> Result<(), crate::MeshError>,
) -> Result<Vec<[i64; 3]>, crate::MeshError> {
    let mut positions = Vec::new();
    if !catalog.has_model_suppression() {
        return Ok(positions);
    }
    if let Some(set) = catalog.suppressed_positions() {
        charge(set.len() * size_of::<[i64; 3]>())?;
        positions
            .try_reserve_exact(set.len())
            .map_err(|_| crate::MeshError::limit("model suppression cache allocation failed"))?;
        positions.extend(set.iter().copied());
        return Ok(positions);
    }

    for region in &scene.regions {
        let mut states = region.states.iter();
        for y in 0..region.size[1] {
            for z in 0..region.size[2] {
                for x in 0..region.size[0] {
                    let palette = states.next().expect("region volume matches its dimensions");
                    if region.palette[palette as usize].is_air() {
                        continue;
                    }
                    let world = [
                        region.origin[0] + i64::from(x),
                        region.origin[1] + i64::from(y),
                        region.origin[2] + i64::from(z),
                    ];
                    if !catalog.suppress_model_at(world) {
                        continue;
                    }
                    if positions.len() == positions.capacity() {
                        let additional = positions.capacity().max(16);
                        let bytes =
                            additional
                                .checked_mul(size_of::<[i64; 3]>())
                                .ok_or_else(|| {
                                    crate::MeshError::limit("model suppression cache overflow")
                                })?;
                        charge(bytes)?;
                        let previous = positions.capacity();
                        positions.try_reserve_exact(additional).map_err(|_| {
                            crate::MeshError::limit("model suppression cache allocation failed")
                        })?;
                        charge(
                            (positions.capacity() - previous - additional) * size_of::<[i64; 3]>(),
                        )?;
                    }
                    positions.push(world);
                }
            }
        }
    }
    positions.sort_unstable();
    positions.dedup();
    Ok(positions)
}

impl PaletteTables {
    // Sorted borrowed keys avoid a hash table with an unaccounted growth policy.
    pub(crate) fn try_surfaces(
        scene: &Scene,
        catalog: &dyn BlockCatalog,
        mut charge: impl FnMut(usize) -> Result<(), crate::MeshError>,
    ) -> Result<(Self, usize), crate::MeshError> {
        let count = scene
            .regions
            .iter()
            .try_fold(0usize, |n, r| n.checked_add(r.used_palette().len()))
            .ok_or_else(|| crate::MeshError::limit("state count overflow"))?;
        let mut states = cache_vec(count, &mut charge)?;
        states.extend(
            scene
                .regions
                .iter()
                .flat_map(|r| r.used_palette().map(|(_, state)| state)),
        );
        let temporary = states.capacity() * size_of::<&BlockStateKey>();
        states.sort_unstable();
        states.dedup();
        let mut regions = cache_vec(scene.regions.len(), &mut charge)?;
        let mut water = false;
        for r in &scene.regions {
            let used = r.used_palette();
            let mut blocks = cache_vec(used.len(), &mut charge)?;
            for (slot, state) in used {
                let id = states.binary_search(&state).expect("indexed palette state");
                let id = u32::try_from(id)
                    .map_err(|_| crate::MeshError::limit("too many surface states"))?;
                let block = catalog.resolve(state);
                let cache = cache_vec(block.model.quads.len(), &mut charge)?;
                let prepared = prepare_block(slot, state, id, block, cache);
                water |= prepared.waterlogged;
                blocks.push(prepared);
            }
            regions.push(blocks);
        }
        let water_style = water.then(|| catalog.resolve(&BlockStateKey::simple("minecraft:water")));
        let suppressed_models = collect_model_suppression(scene, catalog, &mut charge)?;
        Ok((
            Self {
                regions,
                water_style,
                state_models: None,
                suppressed_models,
            },
            temporary,
        ))
    }
    pub(crate) fn max_faces(&self) -> usize {
        self.regions
            .iter()
            .flatten()
            .map(|b| b.quad_cache.len())
            .max()
            .unwrap_or(0)
            + 6
    }

    pub(crate) fn bytes(&self) -> usize {
        self.regions.capacity() * size_of::<Vec<PaletteBlock>>()
            + self.suppressed_models.capacity() * size_of::<[i64; 3]>()
            + self
                .regions
                .iter()
                .map(|r| {
                    r.capacity() * size_of::<PaletteBlock>()
                        + r.iter()
                            .map(|b| b.quad_cache.capacity() * size_of::<CachedQuad>())
                            .sum::<usize>()
                })
                .sum::<usize>()
    }
    pub(crate) fn new<C: BlockCatalog + ?Sized>(scene: &Scene, catalog: &C) -> Self {
        Self::new_with_mode(scene, catalog, false)
    }

    pub(crate) fn new_structured<C: BlockCatalog + ?Sized>(scene: &Scene, catalog: &C) -> Self {
        Self::new_with_mode(scene, catalog, true)
    }

    fn new_with_mode<C: BlockCatalog + ?Sized>(
        scene: &Scene,
        catalog: &C,
        structured: bool,
    ) -> Self {
        let mut state_ids: HashMap<&BlockStateKey, u32> = HashMap::new();
        let mut regions = Vec::with_capacity(scene.regions.len());
        let mut state_models = structured.then(Vec::new);
        let mut needs_water_style = false;

        for region in &scene.regions {
            let used = region.used_palette();
            let mut blocks = Vec::with_capacity(used.len());
            let mut prepare = |slot, state| {
                let next_id = state_ids.len() as u32;
                let state_id = *state_ids.entry(state).or_insert(next_id);
                let block = catalog.resolve(state);
                if let Some(models) = &mut state_models
                    && models.len() == state_id as usize
                {
                    models.push(StateModel {
                        name: state.name.clone(),
                        model: std::sync::Arc::clone(&block.model),
                        color: block.color,
                    });
                }
                if !structured || region.used_palette_index(slot).is_some() {
                    let cache = Vec::with_capacity(block.model.quads.len());
                    let prepared = prepare_block(slot, state, state_id, block, cache);
                    needs_water_style |= prepared.waterlogged;
                    blocks.push(prepared);
                }
            };
            if structured {
                // Public structured state models/colors and IDs cover the full
                // original palettes, including unused non-air entries.
                for (slot, state) in region.palette.iter().enumerate() {
                    prepare(slot, state);
                }
            } else {
                for (slot, state) in used {
                    prepare(slot, state);
                }
            }
            regions.push(blocks);
        }

        let water_style =
            needs_water_style.then(|| catalog.resolve(&BlockStateKey::simple("minecraft:water")));
        let suppressed_models = collect_model_suppression(scene, catalog, &mut |_| Ok(()))
            .expect("model suppression cache allocation failed");
        Self {
            regions,
            water_style,
            state_models,
            suppressed_models,
        }
    }

    pub(crate) fn filter_faces(&mut self, keep: &dyn Fn(&crate::ModelQuad) -> bool) {
        for block in self.regions.iter_mut().flatten() {
            for (cached, face) in block.quad_cache.iter_mut().zip(&block.block.model.quads) {
                cached.skip = !keep(face);
            }
            let kept = block.quad_cache.iter().filter(|face| !face.skip).count();
            block.stream_faces = stream_faces(kept, block.fluid, block.waterlogged);
        }
    }

    /// Suppress only this cell's model, never its neighborhood style or fluid.
    pub(crate) fn suppresses_model(&self, origin: [i32; 3], local: [usize; 3]) -> bool {
        if self.suppressed_models.is_empty() {
            return false;
        }
        let world = std::array::from_fn(|axis| i64::from(origin[axis]) + local[axis] as i64 - 1);
        self.suppressed_models.binary_search(&world).is_ok()
    }

    pub(crate) fn water_style(&self) -> Option<&ResolvedBlock> {
        self.water_style.as_ref()
    }

    /// Every distinct state with its name, model, and colour in canonical
    /// id order. `None` unless the build is structured.
    pub(crate) fn state_models(&self) -> Option<&[StateModel]> {
        self.state_models.as_deref()
    }

    pub(crate) fn block(&self, cell: Cell) -> Option<&PaletteBlock> {
        if cell.is_empty() {
            return None;
        }
        let blocks = self.regions.get(cell.region as usize)?;
        // Detached surface caches cannot borrow Region. Dense original slots
        // still index directly; after a gap the retained slots remain sorted.
        let index = cell.palette as usize;
        if let Some(block) = blocks.get(index)
            && block.slot == cell.palette
        {
            return Some(block);
        }
        let index = blocks
            .binary_search_by_key(&cell.palette, |block| block.slot)
            .ok()?;
        Some(&blocks[index])
    }
}

/// A 16x16x16 page plus its one-block border, resolved in one pass.
pub(crate) struct PageGrid {
    face_masks: Vec<u64>,
    cells: Vec<Cell>,
    occludes: Vec<bool>,
    inner_non_air: u32,
}

impl PageGrid {
    pub(crate) fn bytes() -> usize {
        GRID * GRID * GRID * (size_of::<Cell>() + size_of::<bool>())
    }
    pub(crate) fn try_empty() -> Result<Self, crate::MeshError> {
        let n = GRID * GRID * GRID;
        let mut cells = cache_vec(n, &mut |_| Ok(()))?;
        let mut occludes = cache_vec(n, &mut |_| Ok(()))?;
        cells.resize(n, Cell::EMPTY);
        occludes.resize(n, false);
        Ok(Self {
            face_masks: Vec::new(),
            cells,
            occludes,
            inner_non_air: 0,
        })
    }
    pub(crate) fn empty() -> Self {
        Self {
            face_masks: Vec::new(),
            cells: vec![Cell::EMPTY; GRID * GRID * GRID],
            occludes: vec![false; GRID * GRID * GRID],
            inner_non_air: 0,
        }
    }
    pub(crate) fn reset_count(&mut self) {
        self.inner_non_air = 0;
    }
}

/// The same resolved cells drive both stream admission and geometry emission.
pub(crate) struct PageInput {
    visible: Option<[u16; PAGE * PAGE]>,
    origin: [i32; 3],
    grid: PageGrid,
    single_region: bool,
    quad_offsets: [usize; PAGE + 1],
}

pub(crate) struct PageRows<'a> {
    pub(crate) visible: Option<&'a [u16; PAGE * PAGE]>,
    pub(crate) origin: [i32; 3],
    pub(crate) grid: &'a PageGrid,
    pub(crate) y: std::ops::Range<i64>,
    pub(crate) stream_quads: usize,
}

impl PageInput {
    pub(crate) fn stream_quads(&self) -> usize {
        self.quad_offsets[PAGE]
    }

    pub(crate) fn parts(
        &self,
        max_parts: usize,
        work_per_worker: usize,
    ) -> impl Iterator<Item = PageRows<'_>> {
        // Region order precedes Y order, so overlapping pages stay whole.
        let count = if self.single_region && self.stream_quads() > work_per_worker {
            max_parts.min(PAGE)
        } else {
            1
        };
        (0..count).map(move |i| self.rows(PAGE * i / count..PAGE * (i + 1) / count))
    }

    pub(crate) fn rows(&self, y: std::ops::Range<usize>) -> PageRows<'_> {
        PageRows {
            visible: self.visible.as_ref(),
            origin: self.origin,
            grid: &self.grid,
            stream_quads: self.quad_offsets[y.end] - self.quad_offsets[y.start],
            y: y.start as i64..y.end as i64,
        }
    }

    pub(crate) fn new(
        scene: &Scene,
        view: &SceneBlockView<'_>,
        tables: &PaletteTables,
        page_origin: [i32; 3],
    ) -> Self {
        Self::for_view(scene, view, tables, page_origin, None)
    }

    pub(crate) fn for_view(
        scene: &Scene,
        view: &SceneBlockView<'_>,
        tables: &PaletteTables,
        page_origin: [i32; 3],
        keep: Option<&dyn OwnerFilter>,
    ) -> Self {
        let mut visible = keep.map(|_| [0u16; PAGE * PAGE]);
        let packed = keep.and_then(|filter| filter.rows(page_origin));
        let base = [
            i64::from(page_origin[0]),
            i64::from(page_origin[1]),
            i64::from(page_origin[2]),
        ];
        if let (Some(rows), [region]) = (packed, scene.regions.as_slice())
            && (0..3).all(|a| {
                base[a] > region.origin[a]
                    && base[a] + 16 < region.origin[a] + i64::from(region.size[a])
            })
        {
            return Self::interior(region, tables, page_origin, rows);
        }
        let base_page = [
            base[0].div_euclid(16) as i32,
            base[1].div_euclid(16) as i32,
            base[2].div_euclid(16) as i32,
        ];

        // Resolve the candidate regions for the 3x3x3 page neighbourhood once.
        let empty: &[usize] = &[];
        let mut page_regions = [[[empty; 3]; 3]; 3];
        for (ox, x_slice) in page_regions.iter_mut().enumerate() {
            for (oy, y_slice) in x_slice.iter_mut().enumerate() {
                for (oz, slot) in y_slice.iter_mut().enumerate() {
                    *slot = view.regions_for_page([
                        base_page[0].saturating_add(ox as i32 - 1),
                        base_page[1].saturating_add(oy as i32 - 1),
                        base_page[2].saturating_add(oz as i32 - 1),
                    ]);
                }
            }
        }

        let projected = keep.and_then(|f| f.candidates(page_origin));
        let halo = projected.as_ref().map(interior::halo);
        let owners = packed.as_ref().or(projected.as_ref());
        let mut grid = PageGrid::empty();
        let mut stream_quads = 0usize;
        let mut quad_offsets = [0; PAGE + 1];
        for ly in 0..GRID {
            for lz in 0..GRID {
                let span = halo.as_ref().map_or(0..GRID, |h| {
                    let bits = h[ly * GRID + lz];
                    bits.trailing_zeros() as usize..(32 - bits.leading_zeros()) as usize
                });
                for lx in span {
                    let candidates =
                        page_regions[page_offset(lx)][page_offset(ly)][page_offset(lz)];
                    if candidates.is_empty() {
                        continue;
                    }

                    let world = [
                        base[0] + lx as i64 - 1,
                        base[1] + ly as i64 - 1,
                        base[2] + lz as i64 - 1,
                    ];
                    for &region_index in candidates.iter().rev() {
                        let region = &scene.regions[region_index];
                        if let Some(palette) = region_palette_id(region, world) {
                            let faces = grid.set(
                                [lx, ly, lz],
                                Cell {
                                    region: region_index as u32,
                                    palette,
                                },
                                tables,
                            );
                            if faces > 0
                                && let Some(rows) = &mut visible
                            {
                                let row = (ly - 1) * PAGE + lz - 1;
                                let bit = 1u16 << (lx - 1);
                                if owners.is_some_and(|p| p[row] & bit == 0) {
                                    break;
                                }
                                rows[row] |= bit;
                            }
                            stream_quads = stream_quads.saturating_add(faces);
                            break;
                        }
                    }
                }
            }
            // The border contributes no faces. Keep the cumulative bound so
            // disjoint row ranges share the original reservation exactly.
            if ly <= PAGE {
                quad_offsets[ly] = stream_quads;
            }
        }
        if let (Some(filter), Some(rows), None) = (keep, &mut visible, packed) {
            // Sparse projections are much more expensive than a halo lookup.
            // Resolve the entire halo before asking about surviving cells.
            let mut work = 0usize;
            for (row, bits) in rows.iter_mut().enumerate() {
                let [y, z] = [row / PAGE, row % PAGE];
                let mut candidates = *bits;
                while candidates != 0 {
                    let x = candidates.trailing_zeros() as usize;
                    candidates &= candidates - 1;
                    let i = PageGrid::local_index([x + 1, y + 1, z + 1]);
                    let cell = grid.cell_at_index(i);
                    let block = tables.block(cell).expect("nonempty candidate");
                    if grid.occludes_index(i) && grid.enclosed(i, block) {
                        *bits &= !(1 << x);
                        continue;
                    }
                    let world = [base[0] + x as i64, base[1] + y as i64, base[2] + z as i64];
                    let count = block.block.model.quads.len();
                    let mask = filter.model_faces(
                        world,
                        cell.region as usize,
                        cell.palette as usize,
                        count,
                    );
                    if mask == 0 {
                        *bits &= !(1 << x);
                        continue;
                    }
                    if mask != u64::MAX {
                        if grid.face_masks.is_empty() {
                            grid.face_masks.resize(GRID * GRID * GRID, u64::MAX);
                        }
                        grid.face_masks[i] = mask;
                    }
                    // A mask bounds model emission only. Waterlogged cells
                    // also reserve the independently generated fluid faces.
                    let mut faces = block.stream_faces;
                    if mask != u64::MAX && count <= 64 {
                        faces = faces.min(stream_faces(
                            mask.count_ones() as usize,
                            block.fluid,
                            block.waterlogged,
                        ));
                    }
                    work = work.saturating_add(faces);
                }
                quad_offsets[y + 1] = work;
            }
        }
        Self {
            visible,
            origin: page_origin,
            grid,
            single_region: page_regions[1][1][1].len() == 1,
            quad_offsets,
        }
    }
}

impl PageGrid {
    pub(crate) fn face_mask(&self, index: usize) -> u64 {
        self.face_masks.get(index).copied().unwrap_or(u64::MAX)
    }

    pub(crate) fn get(&self, local: [usize; 3]) -> Cell {
        self.cells[Self::local_index(local)]
    }

    /// Flat index of a page-local cell.
    pub(crate) fn local_index(local: [usize; 3]) -> usize {
        local[0] + GRID * (local[2] + GRID * local[1])
    }

    /// Flat index delta for an offset whose components are in `-1..=1`.
    pub(crate) const fn offset_delta(offset: [i32; 3]) -> isize {
        offset[0] as isize
            + GRID as isize * (offset[2] as isize + GRID as isize * offset[1] as isize)
    }

    pub(crate) const fn face_delta(face: FaceDirection) -> isize {
        let offset = face.offset();
        Self::offset_delta([offset[0] as i32, offset[1] as i32, offset[2] as i32])
    }

    pub(crate) fn cell_at_index(&self, index: usize) -> Cell {
        self.cells[index]
    }

    pub(crate) fn occludes_index(&self, index: usize) -> bool {
        self.occludes[index]
    }

    /// True when all six neighbours are present and occlude.
    ///
    /// `local_index` must belong to a block cell, not the page border, so every
    /// face offset stays inside the grid.
    pub(crate) fn enclosed(&self, local_index: usize, block: &PaletteBlock) -> bool {
        block.occludes
            && block.all_quads_cullable
            && FaceDirection::ALL.into_iter().all(|face| {
                self.occludes_index(local_index.wrapping_add_signed(Self::face_delta(face)))
            })
    }

    pub(crate) fn set(&mut self, local: [usize; 3], cell: Cell, tables: &PaletteTables) -> usize {
        let index = Self::local_index(local);
        self.cells[index] = cell;
        let block = tables.block(cell);
        self.occludes[index] = block.is_some_and(|block| block.occludes);
        let inner = local.iter().all(|value| (1..GRID - 1).contains(value));
        if inner && let Some(block) = block.filter(|block| !block.is_air) {
            self.inner_non_air += 1;
            return block.stream_faces;
        }
        0
    }

    /// Non-air blocks inside the page, excluding the one-block border.
    pub(crate) fn inner_non_air(&self) -> u32 {
        self.inner_non_air
    }
}

fn page_offset(index: usize) -> usize {
    if index == 0 {
        0
    } else if index == GRID - 1 {
        2
    } else {
        1
    }
}
