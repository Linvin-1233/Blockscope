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

#[test]
fn section_cells_reserve_one_byte_through_255_non_air_states() {
    let mut names = vec!["minecraft:air".to_owned()];
    names.extend((1..=4096).map(|i| format!("synthetic:b{i}")));
    let palette = names.iter().map(String::as_str).collect::<Vec<_>>();
    let measure = |values: &[u32]| {
        let scene = scene(vec![region(
            "section",
            [-16, 0, 0],
            [16; 3],
            &palette,
            values,
        )]);
        let mut budget = Budget::new(None);
        let grid = Grid::new(&scene, 1, &mut budget).unwrap();
        for (i, &id) in values.iter().enumerate() {
            let p = [
                -16 + (i % 16) as i32,
                (i / 256) as i32,
                (i / 16 % 16) as i32,
            ];
            assert_eq!(grid.cell(p), (id != 0).then_some([0, id]));
        }
        let peak = budget.peak();
        Grid::new(&scene, 1, &mut Budget::new(Some(peak))).unwrap();
        assert_eq!(
            Grid::new(&scene, 1, &mut Budget::new(Some(peak - 1)))
                .err()
                .unwrap()
                .code,
            MeshErrorCode::MeshLimitExceeded
        );
        (budget.live(), peak)
    };

    let mut values = vec![0; 4096];
    values[4095] = 1;
    let sparse = measure(&values);
    values[4095] = 4096;
    assert_eq!(measure(&values), sparse, "width uses the local ID");
    values.fill(4096);
    assert_eq!(measure(&values), sparse, "width ignores cell density");

    values.fill(0);
    for (i, value) in values.iter_mut().take(255).enumerate() {
        *value = i as u32 + 1;
    }
    let (narrow_live, narrow_peak) = measure(&values);
    values[255] = 256;
    let (wide_live, wide_peak) = measure(&values);
    assert_eq!(wide_live - narrow_live, 4096, "retained section cells");
    assert_eq!(wide_peak - narrow_peak, 4096, "peak allocation");

    for (i, value) in values.iter_mut().enumerate() {
        *value = i as u32 + 1;
    }
    let (dense_live, dense_peak) = measure(&values);
    assert_eq!(dense_live - wide_live, (4096 - 256) * size_of::<[u32; 2]>());

    // Peak budgets from the original u16 grid with the same fixtures.
    assert!(
        wide_peak <= 60_544 && dense_peak <= 106_624,
        "wide sections must fit the previous budgets: 256 states need {wide_peak} bytes (limit 60544), 4096 need {dense_peak} bytes (limit 106624)"
    );
}

#[test]
fn repeated_models_have_the_same_setup_cost_in_catalog_lookups_across_sections() {
    use crate::dda::{DdaLimits, DdaRenderer};
    use blockscope_mesh::{BlockCatalog, ResolvedBlock};
    use std::cell::Cell;
    use std::sync::Arc;

    struct Catalog {
        calls: Cell<usize>,
        stone: ResolvedBlock,
    }
    impl BlockCatalog for Catalog {
        fn resolve(&self, _: &BlockStateKey) -> ResolvedBlock {
            self.calls.set(self.calls.get() + 1);
            self.stone.clone()
        }
    }
    for extended in [false, true] {
        let mut stone =
            ColorBlockCatalog::default().resolve(&BlockStateKey::simple("minecraft:stone"));
        if extended {
            for quad in &mut Arc::make_mut(&mut stone.model).quads {
                for p in &mut quad.vertices {
                    p[0] += 8.0;
                }
            }
        }
        let catalog = Catalog {
            calls: Cell::new(0),
            stone,
        };
        let prepare = |width: u32| {
            catalog.calls.set(0);
            let s = scene(vec![region(
                "run",
                [0; 3],
                [width, 1, 1],
                &["minecraft:stone"],
                &vec![0; width as usize],
            )]);
            let r = DdaRenderer::new(&s, &catalog, None, &options(), DdaLimits::default()).unwrap();
            let end = width as i32;
            assert_eq!(r.grid.max[0], end + i32::from(extended));
            assert_eq!(r.grid.extra([end, 0, 0]).count(), usize::from(extended));
            catalog.calls.get()
        };
        assert_eq!(prepare(16), prepare(16 * 8));
    }
}

#[test]
fn out_of_range_footprints_fail_only_for_occupied_states() {
    use crate::dda::{DdaError, DdaLimits, DdaRenderer};
    use blockscope_mesh::{BlockCatalog, ResolvedBlock};
    use std::sync::Arc;

    struct Catalog(ColorBlockCatalog);
    impl BlockCatalog for Catalog {
        fn resolve(&self, state: &BlockStateKey) -> ResolvedBlock {
            let mut block = self.0.resolve(state);
            if state.name == "test:huge" {
                Arc::make_mut(&mut block.model).quads[0].vertices[0][0] = f32::MAX;
            }
            block
        }
    }
    let catalog = Catalog(ColorBlockCatalog::default());
    for id in [0, 1] {
        let s = scene(vec![region(
            "a",
            [0; 3],
            [1; 3],
            &["minecraft:stone", "test:huge"],
            &[id],
        )]);
        let result = DdaRenderer::new(&s, &catalog, None, &options(), DdaLimits::default());
        if id == 0 {
            assert!(result.is_ok());
        } else {
            assert!(
                matches!(result, Err(DdaError::Mesh(error)) if error.code == MeshErrorCode::CoordinateOverflow)
            );
        }
    }
}
