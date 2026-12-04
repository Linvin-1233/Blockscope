//! Per-block counters for the cost-attribution diagnostic.

/// One block's contribution to every report section.
///
/// The fields add to 23 bytes and `size_of::<Cell>()` is 24 because of the
/// `u64` alignment. The memory budget in the spec is derived from `size_of`,
/// never from field sizes, and a test pins it.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cell {
    /// Six 10-bit counters: three layers crossed with two record classes.
    pub counts: u64,
    /// Quads per face group: six axis groups plus the unassigned group.
    pub face_counts: [u16; 7],
    /// `FLAG_NON_AIR`, `FLAG_OPAQUE`, `FLAG_CUTOUT`, `FLAG_TRANSLUCENT`.
    pub flags: u8,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cell_is_twenty_four_bytes() {
        // The documented memory budget is derived from `size_of`, never from
        // field sizes: the fields add to 23 bytes and the `u64` alignment
        // makes the struct 24. A future field must not change this silently.
        assert_eq!(std::mem::size_of::<Cell>(), 24);
    }
}
