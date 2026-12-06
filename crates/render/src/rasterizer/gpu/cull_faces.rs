use super::{PAGE, PageGraph, opaque_full_cube_predicate, other_axes, page_origin, region_extent};
use blockscope_scene::{Region, Scene};
use std::collections::BTreeSet;

impl PageGraph {
    // The page mesher has already indexed every occupied page. Only the six
    // boundary planes can affect travel, so avoid decoding the world again.
    pub(in super::super) fn from_drawable(scene: &Scene, drawable: &BTreeSet<[i32; 3]>) -> Self {
        let opaque = opaque_full_cube_predicate();
        let regions: Vec<_> = scene
            .regions
            .iter()
            .map(|region| FaceRegion {
                region,
                end: std::array::from_fn(|a| region.origin[a] + i64::from(region.size[a])),
                opaque: region.palette.iter().map(&opaque).collect(),
            })
            .collect();
        let mut covered = Vec::new();
        let closed = drawable
            .iter()
            .map(|&page| {
                let low = page_origin(page).map(i64::from);
                covered.clear();
                covered.extend(regions.iter().rev().filter(|r| {
                    (0..3).all(|a| r.end[a] > low[a] && r.region.origin[a] < low[a] + 16)
                }));
                let mut mask = 0;
                for face in 0..6 {
                    let axis = face / 2;
                    let (u, v) = other_axes(axis);
                    let mut point = low;
                    point[axis] += (face % 2) as i64 * 15;
                    let solid = (0..PAGE).all(|i| {
                        point[u] = low[u] + i64::from(i);
                        (0..PAGE).all(|j| {
                            point[v] = low[v] + i64::from(j);
                            covered
                                .iter()
                                .find_map(|r| r.opaque_at(point))
                                .unwrap_or(false)
                        })
                    });
                    if solid {
                        mask |= 1 << face;
                    }
                }
                (page, mask)
            })
            .collect();
        let (min, max) = region_extent(scene);
        Self {
            closed,
            min,
            max,
            dense: Default::default(),
        }
    }
}

struct FaceRegion<'a> {
    region: &'a Region,
    end: [i64; 3],
    opaque: Vec<bool>,
}

impl FaceRegion<'_> {
    fn opaque_at(&self, point: [i64; 3]) -> Option<bool> {
        if !(0..3).all(|a| (self.region.origin[a]..self.end[a]).contains(&point[a])) {
            return None;
        }
        let [x, y, z]: [u64; 3] =
            std::array::from_fn(|a| (point[a] - self.region.origin[a]) as u64);
        let index = (y * u64::from(self.region.size[2]) + z) * u64::from(self.region.size[0]) + x;
        Some(
            self.opaque
                .get(self.region.states.get(index) as usize)
                .copied()
                .unwrap_or(false),
        )
    }
}
