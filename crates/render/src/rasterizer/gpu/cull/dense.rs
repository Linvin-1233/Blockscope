use super::{OFFSETS, PageGraph};
use std::collections::VecDeque;

// Two bytes per search cell (faces and visitation). Sparse worlds with a
// large bounding box keep the graph's sparse traversal.
const CELL_LIMIT: usize = 8 * 1024 * 1024;

pub(super) struct DenseFaces {
    min: [i32; 3],
    size: [usize; 3],
    faces: Vec<u8>,
}

impl DenseFaces {
    pub(super) fn new(graph: &PageGraph) -> Option<Self> {
        let size = std::array::from_fn(|a| {
            (i64::from(graph.max[a]) - i64::from(graph.min[a]) + 1) as usize
        });
        let count = size.into_iter().try_fold(1usize, usize::checked_mul)?;
        if count > CELL_LIMIT {
            return None;
        }
        let mut grid = Self {
            min: graph.min,
            size,
            faces: vec![0; count],
        };
        for (&page, &mask) in &graph.closed {
            let index = grid.index(page);
            grid.faces[index] = mask;
        }
        Some(grid)
    }

    pub(super) fn index(&self, page: [i32; 3]) -> usize {
        let [x, y, z]: [usize; 3] = std::array::from_fn(|a| (page[a] - self.min[a]) as usize);
        (x * self.size[1] + y) * self.size[2] + z
    }

    // 0 is untested, 1 is off screen, 2 is a visible wall, 3 is traversable.
    pub(super) fn search(
        &self,
        graph: &PageGraph,
        roots: &[[i32; 3]],
        frustum: &dyn Fn([i32; 3]) -> bool,
    ) -> Vec<u8> {
        let mut state = vec![0; self.faces.len()];
        let mut queue = VecDeque::new();
        for &root in roots {
            state[self.index(root)] = 3;
            queue.push_back(root);
        }
        while let Some(page) = queue.pop_front() {
            let mask = self.faces[self.index(page)];
            for (direction, delta) in OFFSETS.iter().enumerate() {
                if mask & (1 << direction) != 0 {
                    continue;
                }
                let next = std::array::from_fn(|a| page[a] + delta[a]);
                if !graph.in_region(next) {
                    continue;
                }
                let i = self.index(next);
                match state[i] {
                    1 | 3 => continue,
                    0 if !frustum(next) => {
                        state[i] = 1;
                        continue;
                    }
                    _ => (),
                }
                if self.faces[i] & (1 << (direction ^ 1)) == 0 {
                    state[i] = 3;
                    queue.push_back(next);
                } else {
                    state[i] = 2;
                }
            }
        }
        state
    }
}
