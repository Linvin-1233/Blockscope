// For each empty tile, pack the lengths of the six empty axial runs into
// the directory word. Distances exclude this tile. No additional GPU storage.
pub(super) fn axial_runs(tiles: [u32; 3], directory: &mut [u32]) {
    let mut stride = 1;
    for (axis, n) in tiles.into_iter().enumerate() {
        let n = n as usize;
        for block in directory.chunks_exact_mut(stride * n) {
            for offset in 0..stride {
                let mut a = 0u32;
                let mut b = 0u32;
                for i in 0..n {
                    for (j, distance, shift) in
                        [(i, &mut a, 10 * axis), (n - 1 - i, &mut b, 10 * axis + 5)]
                    {
                        let tile = &mut block[offset + j * stride];
                        if *tile == 0 || *tile >> 31 != 0 {
                            *tile |= 1 << 31 | (*distance).min(31) << shift;
                            *distance += 1;
                        } else {
                            *distance = 0;
                        }
                    }
                }
            }
        }
        stride *= n;
    }
}
