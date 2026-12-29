mod support;

use blockscope_mesh::owner_index::RegionIndex;
use support::{region, scene};

#[test]
fn group_masks_resolve_overlays_and_do_not_fill_the_gap_between_regions() {
    let origin = [-29_999_999, 1, -2];
    let scene = scene(vec![
        region("stone", origin, [4; 3], &["minecraft:stone"], &[0; 64]),
        region("air", origin, [1; 3], &["minecraft:air"], &[0]),
        region(
            "glass",
            [-29_999_996, 4, 1],
            [1; 3],
            &["minecraft:glass"],
            &[0],
        ),
        region(
            "far",
            [29_999_999, 1, -2],
            [1; 3],
            &["minecraft:stone"],
            &[0],
        ),
    ]);
    let index = RegionIndex::new(&scene);
    assert_eq!(index.cell(origin), Some((1, 0)));
    assert_eq!(index.cell([0, 1, -2]), None);
    assert_eq!(index.cell([29_999_999, 1, -2]), Some((3, 0)));
    let mask = index.masks(origin, |region, _| region == 0);
    assert_eq!(mask.occupied, u64::MAX ^ 1);
    assert_eq!(mask.solid, mask.occupied ^ (1 << 63));
}
