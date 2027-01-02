const EMPTY: u32 = 1 << 31;

// Empty tiles store a box, not six independent rays. Grow across X, then
// the rest of the horizontal plane, then Y. A neighbouring slab is safe
// to absorb only if it covers both transverse extents of the current box.
pub(super) fn pack(tiles: [u32; 3], directory: &mut [u32], bricks: &[u32]) {
    for tile in &mut *directory {
        *tile = if *tile == 0 {
            EMPTY
        } else {
            let start = *tile as usize - 1;
            let brick = &bricks[start..start + 512];
            height_range(brick).map_or(EMPTY, |span| start as u32 | span)
        };
    }

    let [x, y, z] = tiles.map(|n| n as usize);
    for (axis, stride, count) in [(0, 1, x), (2, x * y, z), (1, x, y)] {
        for slab in directory.chunks_exact_mut(stride * count) {
            for i in stride..slab.len() {
                extend(slab, i, i - stride, axis * 10);
                let j = slab.len() - 1 - i;
                extend(slab, j, j + stride, axis * 10 + 5);
            }
        }
    }
}

fn extend(slab: &mut [u32], i: usize, neighbour: usize, shift: u32) {
    let here = slab[i];
    let other = slab[neighbour];
    if here & other & EMPTY == 0 {
        return;
    }
    let covers = |k: u32| ((other >> k) & 31) >= ((here >> k) & 31);
    if shift >= 10 && !(covers(0) && covers(5)) {
        return;
    }
    if (10..20).contains(&shift) && !(covers(20) && covers(25)) {
        return;
    }
    let distance = 1 + ((other >> shift) & 31);
    slab[i] |= distance.min(31) << shift;
}

// Occupied bricks start on 512-word boundaries. Reuse six low bits for
// inclusive Y bounds; links to a neighbouring overhang count as occupied.
fn height_range(brick: &[u32]) -> Option<u32> {
    if brick[0] != 0 && brick[511] != 0 {
        return Some(7 << 3);
    }
    let mut mask = 0u32;
    for (i, row) in brick.as_chunks::<8>().0.iter().enumerate() {
        if row.iter().any(|&v| v != 0) {
            mask |= 1 << (i % 8);
        }
    }
    (mask != 0).then(|| mask.trailing_zeros() | (mask.ilog2() << 3))
}

#[test]
fn empty_boxes_never_cross_diagonal_or_overhanging_geometry() {
    let tiles = [40, 4, 5];
    let index = |x: usize, y: usize, z: usize| x + 40 * (y + 4 * z);
    let mut directory = vec![0; 40 * 4 * 5];
    let mut bricks = [0; 1024];
    bricks[0] = 1;
    bricks[512 + 8 * 2] = 1 << 24;
    bricks[512 + 8 * 6 + 64 * 7] = 1;
    let occupied = [[0, 0, 0], [1, 1, 1], [4, 2, 0], [38, 3, 4]];
    for [x, y, z] in occupied {
        directory[index(x, y, z)] = if x == 0 { 1 } else { 513 };
    }
    pack(tiles, &mut directory, &bricks);
    for z in 0..5 {
        for y in 0..4 {
            for x in 0..40 {
                let word = directory[index(x, y, z)];
                if occupied.contains(&[x, y, z]) {
                    assert_eq!(word, if x == 0 { 0 } else { 512 | 2 | (6 << 3) });
                    continue;
                }
                assert_ne!(word & EMPTY, 0);
                let ranges = [x, y, z].into_iter().enumerate().map(|(axis, v)| {
                    let runs = word >> (10 * axis);
                    let lo = v - (runs & 31) as usize;
                    let hi = v + ((runs >> 5) & 31) as usize;
                    assert!(hi < tiles[axis] as usize);
                    lo..=hi
                });
                for p in occupied {
                    assert!(ranges.clone().zip(p).any(|(r, v)| !r.contains(&v)));
                }
            }
        }
    }
}
