use blockscope_mesh::Rgba;

/// Stable key for reusing equal entity materials inside a snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EntityMaterialKey {
    pub entity_id: String,
    pub variant_id: String,
    pub model_id: String,
    pub selection: String,
    pub known: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum EntityMaterialKind {
    Parts,
    Painting { width: u32, height: u32 },
    Billboard { width: f32, height: f32 },
    Block,
    Item,
    Display,
    Special,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EntityTexture {
    pub path: String,
    pub texture: Option<u16>,
    pub tint: Rgba,
    pub transparent: bool,
    pub missing: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedEntityMaterial {
    pub entity_id: String,
    pub variant_id: String,
    pub kind: EntityMaterialKind,
    pub textures: Vec<EntityTexture>,
    pub fallback_color: Rgba,
    pub known: bool,
}
