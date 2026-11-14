use crate::Transform;
use crate::block::{block_state_from_nbt, quads_for_state};
use crate::item::item_attachment_quads;
use crate::quad::EntityQuad;
use crate::text::component_quads;
use blockscope_entity::{Attachment, AttachmentKind, PartsVariant};
use blockscope_item::ItemSnapshot;
use blockscope_material::MaterialSnapshot;
use blockscope_scene::Entity;
use blockscope_text::{TextComponent, TextOptions, TextSnapshot};
use std::collections::BTreeMap;

#[derive(Debug, Default)]
pub struct AttachmentOutput {
    pub quads: Vec<EntityQuad>,
    pub attachments: u64,
    pub missing_item: bool,
    pub missing_block: bool,
    pub missing_text: bool,
    pub missing_special_handler: bool,
    pub invalid: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn build_attachments(
    entity: &Entity,
    parts: &PartsVariant,
    part_transforms: &BTreeMap<String, Transform>,
    materials: Option<&MaterialSnapshot>,
    items: Option<&ItemSnapshot>,
    text: Option<&TextSnapshot>,
    root: Transform,
    text_offset: u16,
    data_version: i32,
) -> AttachmentOutput {
    let mut output = AttachmentOutput::default();
    for attachment in &parts.attachments {
        if attachment
            .when
            .as_ref()
            .is_some_and(|predicate| !predicate.evaluate(entity))
        {
            continue;
        }
        let part_transform = match &attachment.part {
            Some(part) => match part_transforms.get(part) {
                Some(transform) => *transform,
                None => {
                    output.invalid = true;
                    continue;
                }
            },
            None => root,
        };
        output.attachments += 1;
        match attachment.kind {
            AttachmentKind::Item => {
                let item =
                    item_attachment_quads(attachment, entity, items, data_version, part_transform);
                output.quads.extend(item.quads);
                output.missing_item |= item.missing_item;
                output.missing_special_handler |= item.missing_special_handler;
            }
            AttachmentKind::Block => {
                if let Some(quads) = block_attachment(attachment, entity, materials, part_transform)
                {
                    output.quads.extend(quads);
                } else {
                    output.missing_block = true;
                }
            }
            AttachmentKind::Text => {
                if let (Some(text), Some(value)) = (text, attachment.source.get(&entity.data)) {
                    let component = TextComponent::from_nbt(value);
                    let transform = Transform::from_model_spec(&attachment.transform)
                        .then(Transform::scale([16.0; 3]))
                        .then(part_transform);
                    output.quads.extend(component_quads(
                        &component,
                        text,
                        &TextOptions::default(),
                        transform,
                        text_offset,
                    ));
                } else {
                    output.missing_text = true;
                }
            }
        }
    }
    output
}

fn block_attachment(
    attachment: &Attachment,
    entity: &Entity,
    materials: Option<&MaterialSnapshot>,
    part_transform: Transform,
) -> Option<Vec<EntityQuad>> {
    let value = attachment.source.get(&entity.data)?;
    let state = block_state_from_nbt(value)?;
    let local = Transform::from_model_spec(&attachment.transform)
        .then(Transform::scale([16.0; 3]))
        .then(part_transform);
    let (quads, _known) = quads_for_state(&state, materials, local, true);
    Some(quads)
}

#[cfg(test)]
mod tests {
    use super::build_attachments;
    use blockscope_entity::{Attachment, AttachmentKind, PartsVariant, TransformSpec};
    use blockscope_scene::Entity;
    use std::collections::BTreeMap;

    #[test]
    fn missing_part_marks_the_attachment_invalid() {
        let entity = Entity {
            id: "minecraft:test".to_string(),
            local_pos: [0.0; 3],
            rotation: [0.0, 0.0],
            motion: None,
            data: Default::default(),
        };
        let parts = PartsVariant {
            family: "test".to_string(),
            textures: vec!["entity/test".to_string()],
            texture_selectors: Vec::new(),
            texture_tints: Vec::new(),
            tint: None,
            scale: 1.0,
            pose: None,
            attachments: vec![Attachment {
                part: Some("missing".to_string()),
                kind: AttachmentKind::Item,
                source: blockscope_entity::NbtPath::parse("Item").unwrap(),
                when: None,
                transform: TransformSpec::default(),
            }],
        };
        let output = build_attachments(
            &entity,
            &parts,
            &BTreeMap::new(),
            None,
            None,
            None,
            crate::Transform::IDENTITY,
            0,
            3700,
        );
        assert!(output.invalid);
        assert_eq!(output.attachments, 0);
    }
}
