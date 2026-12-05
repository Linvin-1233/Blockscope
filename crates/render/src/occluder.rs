//! Occluder classification shared by the shipped page graph and the
//! diagnostics module.
//!
//! This module is compiled when either `gpu` or `diagnostics` is enabled: the
//! page graph lives behind the first and the diagnostics behind the second, and
//! neither feature implies the other, so the classification cannot live in
//! either gated module without breaking a build that enables only one.
//!
//! Each entry point is gated on the feature whose consumer needs it, so no
//! configuration compiles a function nothing calls.

#[cfg(feature = "diagnostics")]
use blockscope_mesh::RenderLayer;
use blockscope_mesh::{BlockCatalog, ColorBlockCatalog, ResolvedBlock};
use blockscope_scene::BlockStateKey;

/// The resolved block, or `None` for air. Both entry points resolve through one
/// shared catalogue, whose resolve is cached, rather than one per block.
fn resolve(catalog: &ColorBlockCatalog, state: &BlockStateKey) -> Option<ResolvedBlock> {
    if state.is_air() {
        None
    } else {
        Some(catalog.resolve(state))
    }
}

/// Whether a state is an opaque full cube, which is what lets the mesh builder
/// cull a neighbour's face. This is the predicate the page graph is built with.
#[cfg(feature = "gpu")]
pub(crate) fn is_opaque_full_cube(catalog: &ColorBlockCatalog, state: &BlockStateKey) -> bool {
    resolve(catalog, state).is_some_and(|block| block.occludes())
}

/// How one block state renders, as far as occlusion is concerned.
#[cfg(feature = "diagnostics")]
#[derive(Clone)]
pub(crate) struct BlockClass {
    pub(crate) non_air: bool,
    /// An opaque full cube, so the block can occlude.
    pub(crate) opaque: bool,
    /// The catalogue has a model for this state. An unknown state must not be
    /// treated as opaque, because the diagnostic cannot say what it looks like.
    pub(crate) known: bool,
    pub(crate) cutout: bool,
    pub(crate) translucent: bool,
    /// A fluid, which the coarse rules need to tell from a partial model.
    pub(crate) fluid: bool,
}

/// Classify one state for the occluder grid.
#[cfg(feature = "diagnostics")]
pub(crate) fn classify(catalog: &ColorBlockCatalog, state: &BlockStateKey) -> BlockClass {
    let Some(block) = resolve(catalog, state) else {
        return BlockClass {
            non_air: false,
            opaque: false,
            known: true,
            cutout: false,
            translucent: false,
            fluid: false,
        };
    };
    BlockClass {
        non_air: true,
        opaque: block.occludes(),
        known: block.known,
        cutout: block.layer == RenderLayer::Cutout,
        translucent: block.layer == RenderLayer::Translucent,
        fluid: blockscope_mesh::needs_water_style(state),
    }
}
