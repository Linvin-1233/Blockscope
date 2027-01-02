use super::{BlockStateKey, CachedQuad, GridFace, ResolvedBlock};
use crate::encode_uv;
use crate::shape::{self, FluidState};

/// One region palette entry after material resolution.
pub(crate) struct PaletteBlock {
    pub(crate) block: ResolvedBlock,
    pub(crate) quad_cache: Vec<CachedQuad>,
    /// Faces that can allocate storage before neighbor culling and merging.
    pub(super) stream_faces: usize,
    /// Original region-local slot; only referenced slots have a cache entry.
    pub(super) slot: u32,
    /// Canonical state id shared by equal states in every region.
    pub(crate) state_id: u32,
    pub(crate) is_air: bool,
    pub(crate) culls_same_state: bool,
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

pub(super) fn stream_faces(
    model_faces: usize,
    fluid: Option<FluidState>,
    waterlogged: bool,
) -> usize {
    match (fluid, waterlogged) {
        (None, _) => model_faces,
        (Some(_), true) => model_faces + 6,
        (Some(_), false) => 6,
    }
}

pub(super) fn prepare_block(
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
        culls_same_state: state.culls_same_state(),
        occludes,
        is_end_gateway: shape::EndPortalSurface::from_state(state)
            == Some(shape::EndPortalSurface::Gateway),
        all_quads_cullable,
        fluid,
        waterlogged,
    }
}
