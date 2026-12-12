use super::*;
use crate::dda::{budget::Budget, index::Grid};
use blockscope_mesh::{MeshErrorCode, SceneBlockView};

#[test]
fn sparse_sections_respect_air_and_overlap() {
    let scene = scene(vec![
        region("a", [-18, 0, 0], [36, 1, 1], &["minecraft:stone"], &[0; 36]),
        region(
            "b",
            [-1, 0, 0],
            [2, 1, 1],
            &["minecraft:dirt", "minecraft:air"],
            &[0, 1],
        ),
        region("far", [1000000, 1, 0], [1; 3], &["minecraft:glass"], &[0]),
    ]);
    let view = SceneBlockView::new(&scene, &MeshLimits::default()).unwrap();
    let mut budget = Budget::new(Some(200000));
    let grid = Grid::new(&scene, 10, &mut budget).unwrap();
    for x in -20..20 {
        let expected = view.resolve([x, 0, 0]).filter(|s| !s.state.is_air());
        let actual = grid.cell([x as i32, 0, 0]);
        assert_eq!(
            actual.map(|s| s[0] as usize),
            expected.map(|s| s.region_index)
        );
    }
    assert_eq!(grid.cell([1000000, 1, 0]), Some([2, 0]));
    assert!(budget.peak() < 200000);
    assert_eq!(
        Grid::new(&scene, 2, &mut Budget::new(None))
            .err()
            .unwrap()
            .code,
        MeshErrorCode::PageLimitExceeded
    );
    assert!(Grid::new(&scene, 10, &mut Budget::new(Some(64))).is_err());
}

#[test]
fn section_palette_preserves_indices_above_255() {
    let names: Vec<_> = (0..300).map(|i| format!("synthetic:b{i}")).collect();
    let refs = names.iter().map(String::as_str).collect::<Vec<_>>();
    let s = scene(vec![region(
        "large",
        [0; 3],
        [15, 2, 10],
        &refs,
        &(0..300).collect::<Vec<_>>(),
    )]);
    let grid = Grid::new(&s, 1, &mut Budget::new(None)).unwrap();
    assert_eq!(grid.cell([14, 1, 9]), Some([0, 299]));
}
