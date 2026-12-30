//! Sparse region lookup for visibility walks. No allocation spans the gaps.
use crate::region_palette_id;
use blockscope_scene::Scene;
use std::ops::Range;

/// Bit `x + 4*z + 16*y` describes one cell relative to the group origin.
/// Solid is a candidate for a hit. The caller must check the entry face.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GroupMasks {
    pub occupied: u64,
    pub solid: u64,
}

struct Node {
    min: [i64; 3],
    end: [i64; 3],
    range: Range<usize>,
    children: Option<[usize; 2]>,
}

/// A spatial tree of region bounds in world coordinates. Larger inputs
/// share a leaf between consecutive regions to cap the index at 4096 leaves.
pub struct RegionIndex<'a> {
    scene: &'a Scene,
    leaves: Vec<Range<usize>>,
    nodes: Vec<Node>,
}

impl<'a> RegionIndex<'a> {
    pub fn new(scene: &'a Scene) -> Self {
        let count = scene.regions.len();
        let stride = count.div_ceil(4096).max(1);
        let leaves: Vec<_> = (0..count)
            .step_by(stride)
            .map(|i| i..(i + stride).min(count))
            .collect();
        let mut this = Self {
            scene,
            nodes: Vec::with_capacity(2 * leaves.len()),
            leaves,
        };
        if !this.leaves.is_empty() {
            this.build(0..this.leaves.len());
        }
        this
    }

    fn build(&mut self, range: Range<usize>) -> usize {
        let mut min = [i64::MAX; 3];
        let mut end = [i64::MIN; 3];
        for ids in &self.leaves[range.clone()] {
            for r in &self.scene.regions[ids.clone()] {
                let high = r.max_exclusive().expect("validated region");
                for a in 0..3 {
                    min[a] = min[a].min(r.origin[a]);
                    end[a] = end[a].max(high[a]);
                }
            }
        }
        let id = self.nodes.len();
        self.nodes.push(Node {
            min,
            end,
            range: range.clone(),
            children: None,
        });
        if range.len() > 1 {
            let axis = (0..3).max_by_key(|&a| end[a].abs_diff(min[a])).unwrap();
            let mid = range.len() / 2;
            self.leaves[range.clone()].select_nth_unstable_by_key(mid, |ids| {
                let r = &self.scene.regions[ids.start];
                (r.origin[axis] + i64::from(r.size[axis]) / 2, ids.start)
            });
            let split = range.start + mid;
            self.nodes[id].children =
                Some([self.build(range.start..split), self.build(split..range.end)]);
        }
        id
    }

    /// Visit region IDs intersecting `[min,end)` in spatial order. Region
    /// priority is the original ID, independent of tree order.
    pub fn visit_box(&self, min: [i64; 3], end: [i64; 3], mut visit: impl FnMut(usize)) {
        if !self.nodes.is_empty() {
            self.visit(0, min, end, &mut visit);
        }
    }

    fn visit(&self, id: usize, min: [i64; 3], end: [i64; 3], visit: &mut impl FnMut(usize)) {
        let node = &self.nodes[id];
        if (0..3).any(|a| node.end[a] <= min[a] || node.min[a] >= end[a]) {
            return;
        }
        if let Some([left, right]) = node.children {
            self.visit(left, min, end, visit);
            self.visit(right, min, end, visit);
        } else {
            for region in self.leaves[node.range.start].clone() {
                let r = &self.scene.regions[region];
                let high = r.max_exclusive().expect("validated region");
                if (0..3).all(|a| high[a] > min[a] && r.origin[a] < end[a]) {
                    visit(region);
                }
            }
        }
    }

    /// Return `(region ID, palette ID)`. A later air cell overrides stone.
    pub fn cell(&self, p: [i64; 3]) -> Option<(usize, u32)> {
        let mut owner = None;
        self.visit_box(p, p.map(|v| v.saturating_add(1)), |id| {
            if owner.is_none_or(|(prior, _)| id > prior)
                && let Some(slot) = region_palette_id(&self.scene.regions[id], p)
            {
                owner = Some((id, slot));
            }
        });
        owner
    }

    /// Resolve a 4³ group with one tree traversal. `solid` classifies
    /// non-air cells by region and palette ID using the caller's materials.
    pub fn masks(&self, origin: [i64; 3], solid: impl Fn(usize, u32) -> bool) -> GroupMasks {
        let end = origin.map(|v| v.saturating_add(4));
        let mut owners = [0usize; 64];
        let mut result = GroupMasks::default();
        self.visit_box(origin, end, |id| {
            let r = &self.scene.regions[id];
            let high = r.max_exclusive().expect("validated region");
            let span = |a: usize| origin[a].max(r.origin[a])..end[a].min(high[a]);
            for y in span(1) {
                for z in span(2) {
                    for x in span(0) {
                        let bit =
                            ((x - origin[0]) + 4 * (z - origin[2]) + 16 * (y - origin[1])) as usize;
                        if owners[bit] > id {
                            continue;
                        }
                        let Some(slot) = region_palette_id(r, [x, y, z]) else {
                            continue;
                        };
                        owners[bit] = id;
                        let mask = 1u64 << bit;
                        result.occupied &= !mask;
                        result.solid &= !mask;
                        if !r.palette[slot as usize].is_air() {
                            result.occupied |= mask;
                            if solid(id, slot) {
                                result.solid |= mask;
                            }
                        }
                    }
                }
            }
        });
        result
    }
}
