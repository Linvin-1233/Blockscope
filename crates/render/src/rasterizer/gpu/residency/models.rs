const LINK: u32 = 1 << 24;
const ID: u32 = LINK - 1;

// Links preserve the AO bit on the cell. The owning palette offset and the
// unused liquid mask live in the first word of the referenced row instead.
fn owner(data: &[u32], header: usize, i: usize) -> usize {
    let word = data[i];
    if word & LINK == 0 {
        i
    } else {
        header + ((word & ID) | ((word & 0x7e00_0000) >> 1)) as usize
    }
}

#[test]
fn same_model_culls_both_sides_of_linked_cells_only() {
    // A linked center and its three negative neighbours share a model.
    // The positive neighbours are a different model, overhang-only, and air.
    let header = 8 + 125;
    let mut data = vec![0u32; header + 80];
    data[4..7].fill(5);
    let center = 8 + 62;
    let id = 66;
    data[header + 65] = 1;
    data[header + 66] = 1;
    data[center] = LINK | 67;
    data[header + 67] = id;
    data[header + 68] = 1;
    for delta in [5, 25, 1] {
        data[center - delta] = id;
    }
    data[center + 5] = id + 1;
    data[center + 25] = LINK | 70;
    data[header + 71] = 1;
    let original = data.clone();
    assert!(cache_culling(&mut data, header));
    assert_eq!(data[header + 67], id | 0b010101 << 25);
    for (delta, face) in [(5, 1), (25, 3), (1, 5)] {
        assert_eq!(data[center - delta], id | 1 << (25 + face));
    }
    assert_eq!(data[center + 5], id + 1);
    assert_eq!(data[header + 70], 0);
    clear_culling(&mut data, header);
    assert_eq!(data, original, "fallback must not see fluid masks");
}

// Keep the original projection available for grids with AO occluders, more
// than two face groups, or cutouts that cannot be reduced to a 16x16 mask.
pub(super) fn attach_masks(
    data: &mut Vec<u32>,
    header: usize,
    limit: u64,
    masks: Option<&[[u32; 8]]>,
) -> bool {
    let count = data[header + 45] as usize;
    let Some(masks) = masks.unwrap_or_default().get(..count) else {
        return false;
    };
    if (data.len() + count * 8) as u64 * 4 > limit || data[header + 64] != 0 {
        return false;
    }
    if data.try_reserve(count * 8).is_err() {
        return false;
    }
    data[header + 45] = (data.len() - 8) as u32;
    data.extend_from_slice(masks.as_flattened());
    true
}

// Only non-fluid cells can lend these six bits to the model shader.
// Revert them if the adapter cannot run it or the texture masks don't fit.
pub(super) fn clear_culling(data: &mut [u32], header: usize) {
    for i in 8..header {
        let slot = owner(data, header, i);
        data[slot] &= ID;
    }
}

pub(super) fn cache_culling(data: &mut [u32], header: usize) -> bool {
    let cells = 8..header;
    for i in cells.clone() {
        let slot = owner(data, header, i);
        if data[slot] & !ID != 0 || (slot != i && data[slot + 1] & (1 << 13) != 0) {
            return false;
        }
        let id = (data[slot] & ID) as usize;
        if slot != i && id == 0 && data[slot + 1] == 0 {
            return false;
        }
        if id != 0 && !matches!(data[header - 1 + id] & super::projection::GROUP_MASK, 1 | 2) {
            return false;
        }
    }

    let x = data[4] as usize;
    let xy = x * data[5] as usize;
    for i in cells {
        let slot = owner(data, header, i);
        let id = data[slot] & ID;
        if id == 0 || data[header - 1 + id as usize + 2] & super::grid::KEEP_SHARED_FACE != 0 {
            continue;
        }
        // The test is symmetric. Visit each pair once, retaining the low
        // owner ID and writing both facing bits, never the overhang link.
        let mut mask = 0;
        for (face, j) in [(25, i - x), (27, i - xy), (29, i - 1)] {
            let other = owner(data, header, j);
            if data[other] & ID == id {
                mask |= 1 << face;
                data[other] |= 1 << (face + 1);
            }
        }
        data[slot] |= mask;
    }
    true
}
