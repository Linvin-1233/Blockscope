use super::*;
use crate::dda::{budget::Budget, index::Grid, walk::Ray};
use std::collections::BTreeSet;

#[test]
fn skip_matches_stepwise_including_plane_corner_and_negative_depth() {
    let s = scene(vec![
        region("a", [-19, -1, -1], [1; 3], &["minecraft:stone"], &[0]),
        region("b", [29, 0, 0], [1; 3], &["minecraft:stone"], &[0]),
    ]);
    let grid = Grid::new(&s, 10, &mut Budget::new(None)).unwrap();
    let probe = |dir, origin, skip| {
        let mut visited = BTreeSet::new();
        let counts = Ray { origin, dir }
            .walk(&grid, skip, |p| {
                if grid.cell(p).is_some() {
                    visited.insert(p);
                }
                Ok(())
            })
            .unwrap();
        (visited, counts)
    };
    for dir in [[1., 0., 0.], [-1., 0., 0.]] {
        let (all, a) = probe(dir, [0.; 3], false);
        let (fast, b) = probe(dir, [0.; 3], true);
        assert_eq!(all.len(), 2);
        assert_eq!(all, fast);
        assert!(b.sections > 0 && b.subcells > 0 && b.cells < a.cells);
    }
    let diagonal = scene(vec![
        region("touch", [0, 1, 0], [1; 3], &["minecraft:stone"], &[0]),
        region("end", [2; 3], [1; 3], &["minecraft:stone"], &[0]),
    ]);
    let corner = Grid::new(&diagonal, 4, &mut Budget::new(None)).unwrap();
    for sign in [-1., 1.] {
        let mut cells = vec![];
        Ray {
            origin: [0.; 3],
            dir: [sign; 3],
        }
        .walk(&corner, true, |p| {
            if corner.cell(p).is_some() {
                cells.push(p);
            }
            Ok(())
        })
        .unwrap();
        assert!(cells.contains(&[0, 1, 0]) && cells.contains(&[2; 3]));
    }
    let c = Camera::new(&s.bounds, &options()).unwrap();
    let ray = Ray::pixel(&c, &options(), 4, 8);
    let p = c.project(ray.origin);
    assert!((p[0] - 4.5).abs() < 1e-10 && (p[1] - 8.5).abs() < 1e-10);
}

#[test]
fn overhang_only_sections_are_reachable() {
    let s = scene(vec![region(
        "source",
        [15, 0, 0],
        [1; 3],
        &["minecraft:stone"],
        &[0],
    )]);
    let mut budget = Budget::new(None);
    let mut grid = Grid::new(&s, 4, &mut budget).unwrap();
    grid.add_overhangs(4, &mut budget, |_| Ok(([0; 3], [1, 0, 0])))
        .unwrap();
    assert_eq!(grid.step([16, 0, 0]), 1);
    assert_eq!(grid.extra([16, 0, 0]).collect::<Vec<_>>(), vec![[15, 0, 0]]);
    assert_eq!(grid.max, [17, 1, 1]);
    assert_eq!(s.bounds.max_exclusive, [16, 1, 1]);
}
