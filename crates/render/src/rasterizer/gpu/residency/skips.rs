// An air cell stores its distances to the six sides of a proven empty box.
// Each axis gets one byte: positive in the low nibble, negative in the high.
// Only merge identical transverse extents. Even if a side is capped at 15,
// every point in the resulting box is still covered by one of the inputs.
pub(super) fn fill<const AIR: u32>(table: &mut [u32], stride: usize, plane: usize) {
    // Z, then X, then Y. Bound runs by volume, row and plane respectively:
    // unlike the sheet table the cluster grid has no extra sentinel cells.
    for (size, step, shift) in [(table.len(), plane, 16), (stride, 1, 0), (plane, stride, 8)] {
        for slab in table.chunks_exact_mut(size) {
            for i in 0..slab.len() {
                let word = slab[i];
                if word >> 24 != AIR >> 24 || word & (255 << shift) != 0 {
                    continue;
                }
                let mut last = i;
                while last + step < slab.len() && slab[last + step] == word {
                    last += step;
                }
                let length = (last - i) / step;
                for k in 0..=length {
                    let negative = k.min(15) as u32;
                    let positive = (length - k).min(15) as u32;
                    slab[i + k * step] |= (positive | (negative << 4)) << shift;
                }
            }
        }
    }
}

// Cluster cells have no fluid masks. Bits 25..30 can be nonzero only in a
// link (bit 24 set). Leave the AO occupancy bit clear, as for ordinary air.
const CLUSTER_AIR: u32 = 0x7e00_0000;

pub(super) fn mark_clusters(data: &mut [u32], header: usize) {
    let stride = data[4] as usize;
    let plane = stride * data[5] as usize;
    let cells = &mut data[8..header];
    for word in &mut *cells {
        if *word == 0 {
            *word = CLUSTER_AIR;
        }
    }
    fill::<CLUSTER_AIR>(cells, stride, plane);
}

pub(super) fn restore_clusters(cells: &mut [u32]) {
    for word in cells {
        if *word >> 24 == CLUSTER_AIR >> 24 {
            *word = 0;
        }
    }
}

#[test]
fn unpadded_boxes_stop_at_links_and_never_wrap_rows_or_planes() {
    let (w, h, d) = (19, 5, 6);
    let end = 8 + w * h * d;
    let mut grid = vec![0; end + 1];
    grid[4..7].copy_from_slice(&[w as u32, h as u32, d as u32]);
    let at = |x, y, z| 8 + x + w * (y + h * z);
    grid[at(2, 0, 0)] = 0x7f00_0001;
    grid[at(11, 3, 5)] = 0x8000_0042;
    grid[at(10, 3, 4)] = 0x42;
    let original = grid.clone();
    mark_clusters(&mut grid, end);
    assert_eq!(grid[at(0, 0, 0)] & 255, 1);
    assert_eq!(grid[at(18, 2, 3)] & 255, 15 << 4);
    for (i, &word) in grid[8..end].iter().enumerate() {
        if original[8 + i] != 0 {
            assert_eq!(word, original[8 + i]);
            continue;
        }
        let span = |center: usize, limit: usize, shift: u32| {
            let byte = word >> shift;
            let start = center.checked_sub(((byte >> 4) & 15) as usize).unwrap();
            let last = center + (byte & 15) as usize;
            assert!(last < limit);
            start..=last
        };
        for z in span(i / (w * h), d, 16) {
            for y in span(i / w % h, h, 8) {
                for x in span(i % w, w, 0) {
                    assert_eq!(original[at(x, y, z)], 0);
                }
            }
        }
    }
    restore_clusters(&mut grid[8..end]);
    assert_eq!(grid, original);
}
