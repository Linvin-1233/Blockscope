use blockscope_parallel::Workers;
use blockscope_scene::worker_count;

// The 27 occupancy bits are both the face cull tests and the entire AO
// stencil. The other five bits select a material, not a texture: all six
// faces keep their UVs, tint, lighting and texture in the original records.
const MATERIALS: usize = 32;
const MODEL_BASE: usize = 2048 * 65;
const FACE_BASE: usize = 19 + 85;
const MODEL_WORDS: usize = FACE_BASE + 6 * 19;
const SKIP: u8 = 1;

// Normal, origin, U and V in model order. Order matters at corners, as do
// the signed tangent axes: changing the origin changes f32 cancellation.
// The last two columns are cullface + 1 and the four mesh AO probe codes.
const FACES: [([i8; 12], u32, u32); 6] = [
    ([0, -1, 0, 0, 0, 1, 0, 0, -1, 1, 0, 0], 1, 0x0301_0002),
    ([1, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1], 6, 0x1517_1614),
    ([0, 0, -1, 0, 0, 0, 0, 1, 0, 1, 0, 0], 3, 0x090b_0a08),
    ([0, 0, 1, 1, 0, 1, 0, 1, 0, -1, 0, 0], 4, 0x0c0e_0f0d),
    ([0, 1, 0, 0, 1, 0, 0, 0, 1, 1, 0, 0], 2, 0x0507_0604),
    ([-1, 0, 0, 0, 0, 1, 0, 1, 0, 0, 0, -1], 5, 0x1012_1311),
];

fn cube(model: &[u32; MODEL_WORDS], glass: bool) -> bool {
    if model[0] & super::projection::GROUP_MASK != 1 || model[27..32] != [34, 17, 12, 63, 0] {
        return false;
    }
    let (faces, _) = model[FACE_BASE..].as_chunks::<19>();
    faces.iter().zip(FACES).all(|(q, (basis, cull, probes))| {
        // The two caps map (t,s); each side maps (1-t,1-s).
        let uv = if cull <= 2 {
            [0, 0x1000_0000, 0x1000]
        } else {
            [0x1000_1000, 0x1000, 0x1000_0000]
        };
        q[12..15] == uv
            && (q[16] >> 16 == cull << 2 || (glass && q[16] >> 16 == ((cull << 2) | 2)))
            && (q[18] == probes || q[18] == 0x1818_1818)
            && q[..12]
                .iter()
                .zip(basis)
                .all(|(&v, axis)| f32::from_bits(v) == f32::from(axis))
    })
}

pub(super) fn eligible(data: &[u32], header: usize, sparse: bool) -> bool {
    // Bound the walk (including sparse air) and the roundoff in the same
    // way as the short projected path. No fluid masks or transparent layers.
    if data[header + 64] != 0 || data[4..7].iter().sum::<u32>() > 1024 {
        return false;
    }
    let end = data[3] as usize + 9;
    if sparse && data[4..7].iter().product::<u32>() as usize > data.len() - end {
        // Flattening is only useful for densely populated tile directories.
        return false;
    }
    let Some(records) = data.get(header + MODEL_BASE..end) else {
        return false;
    };
    let (models, extra) = records.as_chunks::<MODEL_WORDS>();
    extra.is_empty()
        && (1..=MATERIALS).contains(&models.len())
        && models.iter().all(|m| cube(m, false))
}

// The mixed path keeps direct cell addresses and samples glass alpha. It
// never repacks the grid and therefore needs no five-bit palette limit.
pub(super) fn mixed(data: &[u32], header: usize) -> bool {
    let end = data[3] as usize + 9;
    let Some(records) = data.get(header + MODEL_BASE..end) else {
        return false;
    };
    let (models, extra) = records.as_chunks::<MODEL_WORDS>();
    data[4..7].iter().sum::<u32>() <= 1024
        && extra.is_empty()
        && !models.is_empty()
        && models.iter().all(|m| cube(m, true))
}

// Codes 0 and 1 are air and a sparse skip, respectively. All other cells
// must be direct, occluding owners. Validate before mutating the upload.
fn code(word: u32, models: usize, directory: &[u32], first: usize) -> Option<u8> {
    if word == 0 {
        return Some(0);
    }
    if word >> 24 != 0x80 {
        return None;
    }
    let id = (word & 0xffffff) as usize;
    let offset = if directory.is_empty() {
        id.checked_sub(MODEL_BASE + 1)?
    } else {
        let address = *directory.get(id.checked_sub(1)?)? as usize;
        (address + 8).checked_sub(first)?
    };
    let index = offset / MODEL_WORDS;
    (index < models && offset.is_multiple_of(MODEL_WORDS)).then(|| index as u8 + 2)
}

fn unpack(data: &[u32], header: usize, sparse: bool, start: usize, codes: &mut [u8]) -> Option<()> {
    let first = header + MODEL_BASE;
    let end = data[3] as usize + 9;
    let models = (end - first) / MODEL_WORDS;
    if !sparse {
        for (out, &word) in codes.iter_mut().zip(&data[8 + start..header]) {
            *out = code(word, models, &[], first)?;
        }
        return Some(());
    }

    // Materialize each tile in world order. Shared bricks can have different
    // neighbours at each use, so AO must be built after this step.
    let directory = &data[header - 65536..header];
    let tiles = &data[8..header - 65536];
    let bricks = &data[end..];
    let x = data[4] as usize;
    let y = data[5] as usize;
    let nx = x.div_ceil(8);
    let ny = y.div_ceil(8);
    for (i, dst) in codes.chunks_exact_mut(x).enumerate() {
        let j = (start / x + i) % y;
        let k = (start / x + i) / y;
        let row = nx * (j / 8 + ny * (k / 8));
        let dy = j & 7;
        for (run, &tile) in dst.chunks_mut(8).zip(&tiles[row..row + nx]) {
            if tile >> 31 != 0 || dy < (tile & 7) as usize || dy > ((tile >> 3) & 7) as usize {
                continue;
            }
            let at = (tile as usize & !511) + 8 * (dy + 8 * (k & 7));
            for (out, &word) in run.iter_mut().zip(&bricks[at..]) {
                *out = code(word, models, directory, first)?;
            }
        }
    }
    Some(())
}

fn pack(codes: &[u8], words: &mut [u32], start: usize, width: usize, plane: usize) {
    // Each X column contributes nine Y/Z bits to three successive stencils.
    // The width bound comes from eligible(). Keep the inner loops contiguous
    // so they can be vectorized without sampling across the one-cell halo.
    let mut columns = [0u32; 1024];
    let columns = &mut columns[..width];
    for (row, dst) in words.chunks_exact_mut(width).enumerate() {
        let i = start + row * width;
        let ids = &codes[i..i + width];
        if i < plane
            || i + plane >= codes.len()
            || i.is_multiple_of(plane)
            || i % plane + width == plane
        {
            for (out, &id) in dst.iter_mut().zip(ids) {
                *out = u32::from(id);
            }
            continue;
        }
        let [a, b, c, d, f, g, h, j] = [
            i - plane - width,
            i - plane,
            i - plane + width,
            i - width,
            i + width,
            i + plane - width,
            i + plane,
            i + plane + width,
        ]
        .map(|at| &codes[at..at + width]);
        for x in 0..width {
            columns[x] = u32::from(a[x] > SKIP)
                | (u32::from(b[x] > SKIP) << 3)
                | (u32::from(c[x] > SKIP) << 6)
                | (u32::from(d[x] > SKIP) << 9)
                | (u32::from(ids[x] > SKIP) << 12)
                | (u32::from(f[x] > SKIP) << 15)
                | (u32::from(g[x] > SKIP) << 18)
                | (u32::from(h[x] > SKIP) << 21)
                | (u32::from(j[x] > SKIP) << 24);
        }
        dst[0] = u32::from(ids[0]);
        dst[width - 1] = u32::from(ids[width - 1]);
        for x in 1..width - 1 {
            let id = ids[x];
            dst[x] = if id <= SKIP {
                u32::from(id)
            } else {
                columns[x - 1] | columns[x] << 1 | columns[x + 1] << 2 | u32::from(id - 2) << 27
            };
        }
    }
}

#[test]
fn sparse_row_batches_distinguish_skips_air_and_remapped_states() {
    let header = 8 + 4 + 65536;
    let first = header + MODEL_BASE;
    let end = first + 2 * MODEL_WORDS;
    let mut data = vec![0; end + 1024];
    data[3] = (end - 9) as u32;
    data[4..7].copy_from_slice(&[10, 9, 3]);
    data[8..12].copy_from_slice(&[2 | 6 << 3, 512 | 2 | 4 << 3, 1 << 31, 1 << 31]);
    data[12] = (first + MODEL_WORDS - 8) as u32;
    data[13] = (first - 8) as u32;
    let row = end + 64 + 2 * 8;
    data[row + 7] = 0x8000_0001;
    data[row + 512] = 0x8000_0002;
    let mut codes = [SKIP; 270];
    for (i, dst) in codes.chunks_mut(70).enumerate() {
        unpack(&data, header, true, i * 70, dst).unwrap();
    }
    assert_eq!(&codes[100..110], &[SKIP; 10]);
    assert_eq!(&codes[110..120], &[0, 0, 0, 0, 0, 0, 0, 3, 2, 0]);
    assert_eq!(&codes[140..150], &[0, 0, 0, 0, 0, 0, 0, 0, SKIP, SKIP]);
    assert_eq!(&codes[170..180], &[SKIP; 10]);
    data[row + 7] |= 1 << 24;
    assert!(unpack(&data, header, true, 110, &mut codes[..10]).is_none());
}

#[test]
fn cube_stencil_preserves_sparse_skips_and_cross_slab_diagonals() {
    let width = 19;
    let plane = width * 11;
    let mut codes = vec![SKIP; plane * 5];
    for z in 1..4 {
        for y in 1..10 {
            for x in 1..width - 1 {
                let i = x + width * y + plane * z;
                codes[i] = [0, 2, 33, 3, 0, SKIP, 7][i % 7];
            }
        }
    }
    let mut words = vec![0; codes.len()];
    for (z, slab) in words.chunks_mut(plane).enumerate() {
        pack(&codes, slab, z * plane, width, plane);
    }
    for (i, &id) in codes.iter().enumerate() {
        let mut expected = u32::from(id);
        if id > SKIP {
            expected = u32::from(id - 2) << 27;
            for k in 0..27 {
                let at = i + k % 3 + width * (k / 3 % 3) + plane * (k / 9) - 1 - width - plane;
                expected |= u32::from(codes[at] > SKIP) << k;
            }
        }
        assert_eq!(words[i], expected, "cell {i}");
    }
}

// For each face pack the four bit positions of each of the three corner
// probes. These rows replace unused recess data, not the entry coefficients.
fn probes(table: &mut [u32]) {
    for (row, (basis, _, _)) in table.as_chunks_mut::<4>().0.iter_mut().zip(FACES) {
        let stride = |i: usize| basis[i] + 3 * basis[i + 1] + 9 * basis[i + 2];
        let center = 13 + stride(0);
        let u = stride(6);
        let v = stride(9);
        let a = [-u, u, u, -u];
        let b = [-v, -v, v, v];
        row[0] = u32::from_le_bytes(a.map(|d| (center + d) as u8));
        row[1] = u32::from_le_bytes(b.map(|d| (center + d) as u8));
        row[2] = u32::from_le_bytes(std::array::from_fn(|i| (center + a[i] + b[i]) as u8));
    }
}

// GridUpload already classified the palette. Decode the cells while the
// driver is compiling, but keep the original grid intact until both succeed.
pub(super) fn prepare(
    data: &mut Vec<u32>,
    header: usize,
    sparse: bool,
    limit: u64,
    threads: u32,
    pipeline: impl FnOnce() -> Option<super::NavigationPipeline>,
) -> Option<super::NavigationPipeline> {
    let width = data[4] as usize;
    let plane = width * data[5] as usize;
    let end = data[3] as usize + 9;
    let len = end + if sparse { plane * data[6] as usize } else { 0 };
    if len as u64 * 4 > limit {
        return None;
    }
    let count = plane * data[6] as usize;
    let mut codes = Vec::new();
    codes.try_reserve_exact(count).ok()?;
    codes.resize(count, SKIP);
    let lanes = worker_count(threads, (count >> 18).min(12));
    let workers = Workers::new(lanes);
    let batch = (count / width).div_ceil(lanes) * width;
    let chunks = codes.chunks_mut(batch).collect();
    if workers
        .map(chunks, |i, dst| {
            unpack(data, header, sparse, i * batch, dst)
        })
        .contains(&None)
    {
        return None;
    }
    let pipeline = pipeline()?;
    data.truncate(len);
    data[header + 59..header + 61].fill(0);
    probes(&mut data[header + 65..header + 65 + 24]);
    let cells = if sparse { end..len } else { 8..header };
    let mut chunks: Vec<_> = data[cells].chunks_mut(batch).enumerate().collect();
    workers.for_each_mut(&mut chunks, |(i, dst)| {
        pack(&codes, dst, *i * batch, width, plane)
    });
    Some(pipeline)
}
