//! Deterministic color-block mesh construction.

mod block_entity;
mod builder;
mod catalog;
mod color;
mod error;
mod export;
mod greedy;
mod mesh;
mod model;
pub mod occupancy;
pub mod owner_index;
mod page;
mod shape;
mod sign;
mod util;
mod view;
mod voxel;

pub use block_entity::{
    BlockEntityGeometry, BlockEntityTexture, EntityCuboid, append_entity_cuboid,
    block_entity_geometry,
};
pub use builder::{
    MeshBatchSink, MeshStream, PageMesher, PageProgress, SurfaceCatalog, SurfaceScratch,
    block_render_bounds, build_mesh, build_mesh_parallel, build_mesh_parallel_with_options,
    build_mesh_parallel_with_options_and_progress, build_mesh_streaming,
    build_mesh_streaming_owned, build_mesh_streaming_owned_with_options,
    build_mesh_streaming_owned_with_options_and_progress, build_mesh_streaming_with_options,
    build_mesh_streaming_with_options_and_progress, build_mesh_with_options, count_mesh_quads,
    estimate_mesh_quads, try_stream_mesh,
};
pub use catalog::{
    BlockCatalog, CatalogError, CatalogErrorCode, ColorBlockCatalog, ColorSnapshot, ResolvedBlock,
    ResolvedStyle, is_pure_fluid, needs_water_style,
};
pub use color::{RenderLayer, Rgba, redstone_color};
pub use error::{MeshError, MeshErrorCode};
pub use export::{write_obj, write_ply};
pub use mesh::{
    AO_LEVELS, BillboardMode, BlockInstance, DisplayOrientation, DisplayScale, Mesh,
    MeshBuildOptions, MeshLimits, MeshPage, MeshStatistics, ModelBillboard, PositionPacking, Quad,
    QuadPositions, StateGeometry, StateInstancingEligibility, UV_SCALE, Vertex,
    ambient_occlusion_level, decode_uv, encode_uv,
};
pub use model::{
    BlockModel, FaceDirection, ModelBox, ModelQuad, NO_TEXTURE, empty_model, face_uv,
    full_cube_model,
};
pub use page::OwnerFilter;
pub use shape::EndPortalSurface;
pub use sign::{SignGeometry, SignPart};
pub use view::{
    ResolvedBlockRef, SceneBlockView, check_page_budget, region_palette_id, visit_occupied_pages,
};

pub const CRATE_NAME: &str = "blockscope-mesh";
