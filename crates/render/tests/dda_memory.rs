//! Measure DDA construction in isolation, before worker scratch or output allocation.
#[path = "support/allocation.rs"]
mod allocation;
mod support;

use blockscope_mesh::{BlockCatalog, ColorBlockCatalog, MeshErrorCode, ResolvedBlock};
use blockscope_render::{
    RenderBackend, RenderOptions,
    band::{BandLayout, Rows},
    dda::{DdaError, DdaLimits, DdaRenderer},
};
use blockscope_scene::BlockStateKey;
use std::sync::Arc;

struct Catalog {
    stone: ResolvedBlock,
    overhang: ResolvedBlock,
}

impl BlockCatalog for Catalog {
    fn resolve(&self, state: &BlockStateKey) -> ResolvedBlock {
        if state.name == "synthetic:b0" {
            self.overhang.clone()
        } else {
            self.stone.clone()
        }
    }
}

#[test]
fn overhang_construction_respects_the_reported_peak() {
    // A full palette needs one span per cell. Only the origin extends outside
    // this section, forcing new section keys and section storage to grow.
    let names: Vec<_> = (0..4096).map(|i| format!("synthetic:b{i}")).collect();
    let scene = support::scene(vec![support::region(
        "full",
        [0; 3],
        [16; 3],
        &names.iter().map(String::as_str).collect::<Vec<_>>(),
        &(0..4096).collect::<Vec<_>>(),
    )]);
    let stone = ColorBlockCatalog::default().resolve(&BlockStateKey::simple("minecraft:stone"));
    let mut overhang = stone.clone();
    for quad in &mut Arc::make_mut(&mut overhang.model).quads {
        for vertex in &mut quad.vertices {
            vertex[0] *= 4097.;
        }
    }
    let catalog = Catalog { stone, overhang };
    let options = RenderOptions {
        backend: RenderBackend::Cpu,
        width: 1,
        height: 1,
        padding: 0.,
        supersample: 1,
        threads: 1,
        ..Default::default()
    };
    let build = |max_bytes| {
        let limits = DdaLimits {
            max_bytes,
            ..Default::default()
        };
        DdaRenderer::new(&scene, &catalog, None, &options, limits)
    };
    let (renderer, allocated) = allocation::measure(|| build(None).unwrap());
    let layout = BandLayout::new(&options, 1).unwrap();
    let stats = renderer
        .render(Rows::new(layout, |_: &[u8]| Ok(())))
        .unwrap();
    let peak = stats.index_bytes;
    assert!(allocated <= peak, "allocated {allocated}, reported {peak}");
    build(Some(peak)).unwrap();
    assert!(matches!(
        build(Some(peak - 1)),
        Err(DdaError::Mesh(e)) if e.code == MeshErrorCode::MeshLimitExceeded
    ));
}
