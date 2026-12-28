use crate::{BlockEntity, BlockStateKey, Entity, PackedIndices};

/// A canonical scene region in its own local coordinate system.
#[derive(Debug, Clone, PartialEq)]
pub struct Region {
    pub name: String,
    pub origin: [i64; 3],
    pub size: [u32; 3],
    pub data_version: i32,
    pub palette: Vec<BlockStateKey>,
    pub states: PackedIndices,
    pub block_entities: Vec<BlockEntity>,
    pub entities: Vec<Entity>,
    pub pending_block_tick_count: usize,
    pub pending_fluid_tick_count: usize,
}

impl Region {
    pub fn volume(&self) -> u64 {
        self.states.volume()
    }

    /// Referenced palette slots in ascending original ID order, including
    /// separate slots that name equal states. Invalid packed IDs are excluded;
    /// scene construction still rejects them during statistics validation.
    /// The immutable packed indices cache this selection for repeated calls.
    pub fn used_palette(&self) -> impl ExactSizeIterator<Item = (usize, &BlockStateKey)> + '_ {
        self.states
            .used_ids(self.palette.len())
            .map(|id| (id, &self.palette[id]))
    }

    /// Dense position in [`Self::used_palette`], or `None` for unused or invalid
    /// IDs. The returned index addresses a table collected from that iterator,
    /// not the original region palette.
    #[inline]
    pub fn used_palette_index(&self, id: usize) -> Option<usize> {
        self.palette.get(id)?;
        self.states.used_index(id)
    }

    pub fn max_exclusive(&self) -> Option<[i64; 3]> {
        let mut result = [0i64; 3];
        for (axis, value) in result.iter_mut().enumerate() {
            *value = self.origin[axis].checked_add(i64::from(self.size[axis]))?;
        }
        Some(result)
    }
}
