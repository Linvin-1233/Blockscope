use crate::error::EntityMeshError;
use blockscope_item::ItemSnapshot;
use blockscope_material::{MaterialSnapshot, TextureSet};
use blockscope_text::TextSnapshot;

/// One merged texture set plus the offset for each source.
#[derive(Debug, Clone)]
pub struct TextureSources {
    pub textures: TextureSet,
    pub entity_offset: u16,
    pub item_offset: u16,
    pub text_offset: u16,
}

#[derive(Clone, Copy)]
pub(crate) struct TextureOffsets {
    pub entity: u16,
    pub item: u16,
    pub text: u16,
}

impl TextureSources {
    pub(crate) fn offsets(&self) -> TextureOffsets {
        TextureOffsets {
            entity: self.entity_offset,
            item: self.item_offset,
            text: self.text_offset,
        }
    }

    pub fn merge(
        materials: Option<&MaterialSnapshot>,
        entity: &TextureSet,
        item: Option<&TextureSet>,
        text: Option<&TextureSet>,
    ) -> Result<Self, EntityMeshError> {
        Self::merge_sets(
            materials.map(|materials| materials.textures()),
            entity,
            item,
            text,
        )
    }

    pub fn merge_sets(
        materials: Option<&TextureSet>,
        entity: &TextureSet,
        item: Option<&TextureSet>,
        text: Option<&TextureSet>,
    ) -> Result<Self, EntityMeshError> {
        let mut textures = materials.cloned().unwrap_or_default();
        let entity_offset = textures.append(entity).ok_or_else(|| {
            EntityMeshError::texture("entity textures exceed the merged texture id range")
        })?;
        let item_offset = match item {
            Some(item) => textures.append(item).ok_or_else(|| {
                EntityMeshError::texture("item textures exceed the merged texture id range")
            })?,
            None => 0,
        };
        let text_offset = match text {
            Some(text) => textures.append(text).ok_or_else(|| {
                EntityMeshError::texture("text textures exceed the merged texture id range")
            })?,
            None => 0,
        };
        Ok(Self {
            textures,
            entity_offset,
            item_offset,
            text_offset,
        })
    }

    pub fn merge_snapshots(
        materials: Option<&MaterialSnapshot>,
        entity: &blockscope_material::EntitySnapshot,
        item: Option<&ItemSnapshot>,
        text: Option<&TextSnapshot>,
    ) -> Result<Self, EntityMeshError> {
        Self::merge(
            materials,
            entity.textures(),
            item.map(ItemSnapshot::textures),
            text.map(TextSnapshot::textures),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::TextureSources;
    use blockscope_material::TextureSet;

    fn texture(rgba: [u8; 4]) -> TextureSet {
        let mut set = TextureSet::new();
        set.insert_rgba(1, 1, rgba.to_vec()).unwrap();
        set
    }

    #[test]
    fn offsets_follow_material_entity_item_text_order() {
        let entity = texture([1, 2, 3, 255]);
        let item = texture([4, 5, 6, 255]);
        let text = texture([7, 8, 9, 255]);
        let merged = TextureSources::merge(None, &entity, Some(&item), Some(&text)).unwrap();
        assert_eq!(merged.textures.len(), 3);
        assert_eq!(merged.entity_offset, 0);
        assert_eq!(merged.item_offset, 1);
        assert_eq!(merged.text_offset, 2);
        assert_eq!(
            merged.textures.get(merged.item_offset).unwrap().rgba,
            [4, 5, 6, 255]
        );
    }

    #[test]
    fn material_textures_keep_the_zero_offset() {
        let mut materials = TextureSet::new();
        materials.insert_rgba(1, 1, vec![10, 20, 30, 255]).unwrap();
        let entity = texture([1, 2, 3, 255]);
        let merged = TextureSources::merge_sets(Some(&materials), &entity, None, None).unwrap();
        assert_eq!(merged.entity_offset, 1);
        assert_eq!(merged.textures.get(0).unwrap().rgba, [10, 20, 30, 255]);
        assert_eq!(merged.textures.get(1).unwrap().rgba, [1, 2, 3, 255]);
    }
}
