use blockscope_nbt::NbtCompound;

/// A Minecraft entity stored in normalized region-local coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct Entity {
    pub id: String,
    pub local_pos: [f64; 3],
    pub rotation: [f32; 2],
    pub motion: Option<[f64; 3]>,
    pub data: NbtCompound,
}

impl Entity {
    pub fn world_pos(&self, region_origin: [i64; 3]) -> [f64; 3] {
        [
            region_origin[0] as f64 + self.local_pos[0],
            region_origin[1] as f64 + self.local_pos[1],
            region_origin[2] as f64 + self.local_pos[2],
        ]
    }
}
