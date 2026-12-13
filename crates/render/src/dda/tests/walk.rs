use super::*;
use crate::dda::{budget::Budget, index::Grid, walk::Ray};
use std::collections::BTreeSet;

#[test]
fn grazing_intervals_allow_roundoff_but_reject_separated_slabs() {
    for offset in [0, 1_000_000, -1_000_000] {
        let s = scene(vec![region(
            "cube",
            [offset, offset, 0],
            [1; 3],
            &["minecraft:stone"],
            &[0],
        )]);
        let grid = Grid::new(&s, 1, &mut Budget::new(None)).unwrap();
        let base = offset as f64;
        for sign in [-1., 1.] {
            for skip in [false, true] {
                let visits = |y| {
                    let ray = Ray {
                        origin: [base - 0.5, y, 0.5],
                        dir: [sign, sign, 0.],
                    };
                    ray.walk(&grid, skip, |_| Ok(())).unwrap().cells
                };
                assert_eq!(visits((base + 0.5).next_up()), 1);
                assert_eq!(visits(base + 0.500_001), 0);
            }
        }
    }
}

#[test]
fn near_parallel_rays_follow_both_owners_without_snapping_real_slopes() {
    for z in [-1_000_000, 0, 1_000_000] {
        let s = scene(vec![region(
            "strip",
            [0, 0, z],
            [3, 1, 1],
            &["minecraft:stone"],
            &[0; 3],
        )]);
        let grid = Grid::new(&s, 2, &mut Budget::new(None)).unwrap();
        let cells = |height, dx, dz, skip| {
            let mut owners = BTreeSet::new();
            Ray {
                origin: [1.5, 0.5, height],
                dir: [dx, 0., dz],
            }
            .walk(&grid, skip, |p| {
                if grid.cell(p).is_some() {
                    owners.insert(p[0]);
                }
                Ok(())
            })
            .unwrap();
            owners
        };
        for skip in [false, true] {
            for dx in [-1., 1.] {
                for dz in [-f64::EPSILON, f64::EPSILON] {
                    for plane in [z as f64, z as f64 + 1.] {
                        assert_eq!(cells(plane, dx, dz, skip), BTreeSet::from([0, 1, 2]));
                    }
                    assert!(cells(z as f64 - 0.001, dx, dz, skip).is_empty());
                    assert!(cells(z as f64 + 1.001, dx, dz, skip).is_empty());
                }
            }
            // A real slope enters the top face at x=1.5. The preceding cell is outside.
            assert_eq!(
                cells(z as f64 + 1., 1., -1e-6, skip),
                BTreeSet::from([1, 2])
            );
        }
    }
}

#[test]
fn near_parallel_ray_can_reach_a_distant_slab_from_outside() {
    let s = scene(vec![region(
        "distant",
        [100, 0, 0],
        [1; 3],
        &["minecraft:stone"],
        &[0],
    )]);
    let grid = Grid::new(&s, 1, &mut Budget::new(None)).unwrap();
    let ray = Ray {
        // This starts outside the boundary tolerance but crosses z=1 at t=64.
        origin: [0., 0.5, 1. + 64. * f64::EPSILON],
        dir: [1., 0., -f64::EPSILON],
    };
    for skip in [false, true] {
        let mut touched = false;
        ray.walk(&grid, skip, |p| {
            touched |= p == [100, 0, 0];
            Ok(())
        })
        .unwrap();
        assert!(touched);
    }
}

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
fn axis_aligned_gap_between_distant_blocks_is_crossed_in_one_jump() {
    let s = scene(vec![
        region("front", [0, 0, 16000], [1; 3], &["minecraft:stone"], &[0]),
        region("back", [0, 0, -16000], [1; 3], &["minecraft:stone"], &[0]),
    ]);
    let grid = Grid::new(&s, 10, &mut Budget::new(None)).unwrap();
    for direction in [-1., 1.] {
        let mut hits = BTreeSet::new();
        let stats = Ray {
            origin: [0.5; 3],
            dir: [0., 0., direction],
        }
        .walk(&grid, true, |p| {
            if grid.cell(p).is_some() {
                hits.insert(p);
            }
            Ok(())
        })
        .unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(stats.sections, 1999);
        assert!(stats.iterations < 32);
    }
}

#[test]
fn distant_air_never_expands_the_walk() {
    let air = |z| region("air", [0, 0, z], [1; 3], &["minecraft:air"], &[0]);
    for with_stone in [false, true] {
        let mut parts = vec![air(-29_000_000), air(29_000_000)];
        if with_stone {
            parts.push(region("near", [0; 3], [1; 3], &["minecraft:stone"], &[0]));
        }
        let s = scene(parts);
        let grid = Grid::new(&s, 10, &mut Budget::new(None)).unwrap();
        assert!(grid.max[2].saturating_sub(grid.min[2]) <= 1);
        let counts = Ray {
            origin: [0.5; 3],
            dir: [0., 0., -1.],
        }
        .walk(&grid, true, |_| Ok(()))
        .unwrap();
        assert_eq!(counts.sections, 0);
        assert_eq!(counts.cells > 0, with_stone);
    }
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
