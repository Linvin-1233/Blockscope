mod support;

use blockscope_mesh::{ColorBlockCatalog, MeshPage, MeshStream, OwnerFilter};
use std::ops::ControlFlow;

fn selected(filter: &dyn OwnerFilter) -> Vec<blockscope_mesh::Quad> {
    // The first visible block touches a hidden stone on the page border.
    let mut cells = vec![0; 18 * 18 * 18];
    for x in [0, 1, 16] {
        cells[18 * 19 + x] = 1;
    }
    let scene = support::scene(vec![support::region(
        "offset",
        [-1; 3],
        [18; 3],
        &["minecraft:air", "minecraft:stone"],
        &cells,
    )]);
    let snapshot = ColorBlockCatalog::default().snapshot(scene.regions[0].palette.iter().cloned());
    let mut quads = Vec::new();
    let result = MeshStream {
        scene: &scene,
        limits: &Default::default(),
        threads: 2,
        options: Default::default(),
        progress: None,
    }
    .try_stream_visible_to(&snapshot, Some(&|_| true), filter, &mut |pages: Vec<
        MeshPage,
    >| {
        for page in pages {
            quads.extend(page.quads);
        }
        ControlFlow::<()>::Continue(())
    })
    .unwrap();
    assert!(result.is_continue());
    quads
}

#[test]
fn packed_rows_keep_region_offsets_and_the_occluding_halo() {
    struct Rows;
    impl OwnerFilter for Rows {
        fn visible(&self, _: [i64; 3], _: usize, _: usize) -> bool {
            false
        }
        fn rows(&self, origin: [i32; 3]) -> Option<[u16; 256]> {
            (origin == [0; 3]).then(|| {
                let mut rows = [0; 256];
                rows[0] = 0x8001;
                rows
            })
        }
    }
    let reference = selected(&|p: [i64; 3]| p[0] >= 0);
    assert_eq!(reference.len(), 11);
    assert_eq!(selected(&Rows), reference);
}

#[test]
fn face_selection_preserves_original_model_indices_after_neighbor_culling() {
    struct Faces;
    impl OwnerFilter for Faces {
        fn visible(&self, p: [i64; 3], _: usize, _: usize) -> bool {
            p[0] >= 0
        }
        fn faces(&self, p: [i64; 3], _: usize, _: usize) -> u32 {
            if p[0] >= 0 { 0b11_0001 } else { 0 }
        }
    }
    let reference = selected(&|p: [i64; 3]| p[0] >= 0);
    // First cube has no west face (model index 4), second cube has all six.
    let expected = [0, 4, 5, 9, 10].map(|i| reference[i].clone());
    assert_eq!(selected(&Faces), expected);
}
