mod eyes;
mod index;
mod parity;
mod reference;
mod render;
mod texture;
mod walk;
use crate::{Camera, RenderBackend, RenderOptions};
use blockscope_mesh::{ColorBlockCatalog, MeshLimits, build_mesh};
use blockscope_scene::{BlockStateKey, PackedIndices, Region, Scene};
fn region(
    name: &str,
    origin: [i64; 3],
    size: [u32; 3],
    palette: &[&str],
    values: &[u32],
) -> Region {
    Region {
        name: name.to_owned(),
        origin,
        size,
        data_version: 3700,
        palette: palette.iter().map(|s| BlockStateKey::simple(*s)).collect(),
        states: PackedIndices::from_values(PackedIndices::bits_for_palette(palette.len()), values)
            .unwrap(),
        block_entities: vec![],
        entities: vec![],
        pending_block_tick_count: 0,
        pending_fluid_tick_count: 0,
    }
}
fn scene(regions: Vec<Region>) -> Scene {
    Scene::new(Default::default(), regions, vec![]).unwrap()
}
fn options() -> RenderOptions {
    RenderOptions {
        width: 61,
        height: 53,
        supersample: 1,
        padding: 3.,
        threads: 1,
        backend: RenderBackend::Cpu,
        ..Default::default()
    }
}
