use blockscope_scene::Scene;
use std::collections::HashMap;

// Single-state scenes without air are a union of solid region boxes.
// Intern the boundary coverage patterns, so repeated 8³ tiles share both
// their material and their exact occupancy. The first tile is always full.
pub(super) fn fill(
    scene: &Scene,
    tiles: [u32; 3],
    directory: &mut [u32],
    bricks: &mut Vec<u32>,
    word: u32,
    limit: usize,
) -> Option<()> {
    let mut masks = vec![[0; 8], [u64::MAX; 8]];
    let mut patterns = HashMap::from([([u64::MAX; 8], 1u32)]);
    for region in &scene.regions {
        let lo: [u32; 3] =
            std::array::from_fn(|a| (region.origin[a] - scene.bounds.min[a] + 1) as u32);
        let hi: [u32; 3] = std::array::from_fn(|a| lo[a] + region.size[a]);
        for z in lo[2] / 8..hi[2].div_ceil(8) {
            for y in lo[1] / 8..hi[1].div_ceil(8) {
                for x in lo[0] / 8..hi[0].div_ceil(8) {
                    let addr = &mut directory[(x + tiles[0] * (y + tiles[1] * z)) as usize];
                    if *addr == 1 {
                        continue;
                    }
                    let start = [x * 8, y * 8, z * 8];
                    let a: [u32; 3] = std::array::from_fn(|i| lo[i].saturating_sub(start[i]));
                    let b: [u32; 3] = std::array::from_fn(|i| (hi[i] - start[i]).min(8));
                    if a == [0; 3] && b == [8; 3] {
                        *addr = 1;
                        continue;
                    }
                    let mut mask = masks[*addr as usize];
                    let row = (1u64 << b[0]) - (1u64 << a[0]);
                    let plane = (a[1]..b[1]).fold(0, |m, i| m | (row << (8 * i)));
                    for k in a[2]..b[2] {
                        mask[k as usize] |= plane;
                    }
                    if masks.len() >= 1 << 18 {
                        return None;
                    }
                    *addr = *patterns.entry(mask).or_insert_with(|| {
                        masks.push(mask);
                        masks.len() as u32 - 1
                    });
                }
            }
        }
    }
    let mut offset = vec![0u32; masks.len()];
    bricks.clear();
    if limit < 512 {
        return None;
    }
    bricks.resize(512, word);
    for addr in directory.iter_mut().filter(|a| **a > 1) {
        let i = *addr as usize;
        if offset[i] != 0 {
            *addr = offset[i];
            continue;
        }
        if bricks.len() + 512 > limit {
            return None;
        }
        *addr = bricks.len() as u32 + 1;
        offset[i] = *addr;
        for plane in masks[i] {
            bricks.extend((0..64).map(|bit| if plane & (1 << bit) != 0 { word } else { 0 }));
        }
    }
    Some(())
}
