use crate::Transform;
use crate::block::{attachment_state, quads_for_state};
use crate::item::item_attachment_quads;
use crate::quad::EntityQuad;
use crate::text::component_quads;
use blockscope_entity::{Attachment, AttachmentKind, EntityState, PartsVariant};
use blockscope_item::ItemSnapshot;
use blockscope_material::MaterialSnapshot;
use blockscope_nbt::NbtValue;
use blockscope_scene::{BlockStateKey, Entity};
use blockscope_text::{TextComponent, TextOptions, TextSnapshot};
use std::collections::BTreeMap;

mod minecart;
use minecart::minecart_display;

pub(crate) fn block_attachment_states(
    parts: &PartsVariant,
    attachment: &Attachment,
    entity: &Entity,
    state: &EntityState,
    data_version: i32,
) -> impl Iterator<Item = BlockStateKey> {
    let display = minecart_display(parts, attachment, entity, state, data_version);
    let other = if display.is_none() {
        attachment_state(attachment, entity, state)
    } else {
        None
    };
    display
        .into_iter()
        .flat_map(|display| display.block_states())
        .chain(other)
}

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
    state: &EntityState,
    parts: &PartsVariant,
    part_transforms: &BTreeMap<String, Transform>,
    materials: Option<&MaterialSnapshot>,
    items: Option<&ItemSnapshot>,
    text: Option<&TextSnapshot>,
    root: Transform,
    item_offset: u16,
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
        let minecart_block = match minecart_display(parts, attachment, entity, state, data_version)
        {
            Some(display) => match display.select(materials) {
                Some(selected) => Some(selected),
                None => continue,
            },
            None => None,
        };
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
                let item = item_attachment_quads(
                    attachment,
                    entity,
                    items,
                    item_offset,
                    data_version,
                    part_transform,
                );
                output.quads.extend(item.quads);
                output.missing_item |= item.missing_item;
                output.missing_special_handler |= item.missing_special_handler;
            }
            AttachmentKind::Block => {
                if let Some(quads) = block_attachment(
                    attachment,
                    entity,
                    state,
                    materials,
                    part_transform,
                    minecart_block,
                ) {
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
    state: &EntityState,
    materials: Option<&MaterialSnapshot>,
    part_transform: Transform,
    minecart_block: Option<(BlockStateKey, i32)>,
) -> Option<Vec<EntityQuad>> {
    let (block_state, y_offset) = match minecart_block {
        Some(selected) => selected,
        None => (
            attachment_state(attachment, entity, state)?,
            attachment.display_offset.as_ref().map_or(0, |offset| {
                offset
                    .source
                    .get(&entity.data)
                    .and_then(integer)
                    .unwrap_or(offset.default)
            }),
        ),
    };
    let mut spec = attachment.transform.clone();
    spec.translation[1] += y_offset as f32;
    let spec_transform = if attachment.centered {
        Transform::from_model_spec(&spec)
    } else {
        Transform::from_pose_stack_spec(&spec)
    };
    let local = spec_transform
        .then(Transform::scale([16.0; 3]))
        .then(part_transform);
    let (quads, _known) = quads_for_state(&block_state, materials, local, attachment.centered);
    Some(quads)
}

fn integer(value: &NbtValue) -> Option<i32> {
    match value {
        NbtValue::Byte(value) => Some(i32::from(*value)),
        NbtValue::Short(value) => Some(i32::from(*value)),
        NbtValue::Int(value) => Some(*value),
        NbtValue::Long(value) => i32::try_from(*value).ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::build_attachments;
    use blockscope_entity::{
        Attachment, AttachmentKind, DisplayOffsetSpec, EntityState, NbtPath, PartsVariant,
        TransformSpec,
    };
    use blockscope_material::{AssetSource, MaterialSet};
    use blockscope_nbt::{NbtCompound, NbtValue};
    use blockscope_scene::{BlockStateKey, Entity};
    use std::collections::BTreeMap;
    use std::fs::{self, File};
    use std::io::BufWriter;
    use std::path::Path;

    fn write_test_pack(root: &Path) {
        fs::create_dir_all(root.join("assets/minecraft/blockstates")).unwrap();
        fs::write(
            root.join("assets/minecraft/blockstates/test_block.json"),
            r#"{"variants":{"":{"model":"minecraft:block/test_block"}}}"#,
        )
        .unwrap();
        fs::create_dir_all(root.join("assets/minecraft/models/block")).unwrap();
        fs::write(
            root.join("assets/minecraft/models/block/test_block.json"),
            r##"{
                "textures": {"all": "block/test_block"},
                "elements": [{
                    "from": [0, 0, 0],
                    "to": [16, 16, 16],
                    "faces": {
                        "down": {"texture": "#all"},
                        "up": {"texture": "#all"},
                        "north": {"texture": "#all"},
                        "south": {"texture": "#all"},
                        "west": {"texture": "#all"},
                        "east": {"texture": "#all"}
                    }
                }]
            }"##,
        )
        .unwrap();
        fs::write(
            root.join("assets/minecraft/blockstates/saved_block.json"),
            r#"{"variants":{"":{"model":"minecraft:block/saved_block"}}}"#,
        )
        .unwrap();
        fs::write(
            root.join("assets/minecraft/models/block/saved_block.json"),
            r##"{
                "textures": {"all": "block/test_block"},
                "elements": [{
                    "from": [0, 0, 0],
                    "to": [16, 8, 16],
                    "faces": {
                        "down": {"texture": "#all"},
                        "up": {"texture": "#all"},
                        "north": {"texture": "#all"},
                        "south": {"texture": "#all"},
                        "west": {"texture": "#all"},
                        "east": {"texture": "#all"}
                    }
                }]
            }"##,
        )
        .unwrap();
        fs::create_dir_all(root.join("assets/minecraft/textures/block")).unwrap();
        let path = root.join("assets/minecraft/textures/block/test_block.png");
        let mut encoder = png::Encoder::new(BufWriter::new(File::create(path).unwrap()), 16, 16);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[255u8; 16 * 16 * 4]).unwrap();
        writer.finish().unwrap();
    }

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
            texture_overlays: Vec::new(),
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
                default_state: None,
                fixed_state: None,
                display_offset: None,
                centered: true,
                item_context: Default::default(),
            }],
        };
        let output = build_attachments(
            &entity,
            &EntityState::Default,
            &parts,
            &BTreeMap::new(),
            None,
            None,
            None,
            crate::Transform::IDENTITY,
            0,
            0,
            3700,
        );
        assert!(output.invalid);
        assert_eq!(output.attachments, 0);
    }

    #[test]
    fn block_attachment_uses_the_default_state_and_display_offset() {
        let dir = tempfile::tempdir().unwrap();
        write_test_pack(dir.path());
        let mut source = AssetSource::new();
        source.add_dir(dir.path()).unwrap();
        let materials = MaterialSet::open(source).unwrap();
        let snapshot = materials.snapshot([
            BlockStateKey::simple("minecraft:test_block"),
            BlockStateKey::simple("minecraft:saved_block"),
        ]);

        let mut data = NbtCompound::default();
        data.insert("DisplayOffset".to_string(), NbtValue::Int(10));
        let entity = Entity {
            id: "minecraft:test".to_string(),
            local_pos: [0.0; 3],
            rotation: [0.0, 0.0],
            motion: None,
            data,
        };
        let parts = PartsVariant {
            family: "test".to_string(),
            textures: vec!["entity/minecart/minecart".to_string()],
            texture_selectors: Vec::new(),
            texture_overlays: Vec::new(),
            texture_tints: Vec::new(),
            tint: None,
            scale: 1.0,
            pose: None,
            attachments: vec![Attachment {
                part: None,
                kind: AttachmentKind::Block,
                source: NbtPath::parse("DisplayState").unwrap(),
                item_context: Default::default(),
                when: None,
                transform: TransformSpec {
                    translation: [-8.0, -8.0, 8.0],
                    rotation: [0.0, 90.0, 0.0],
                    scale: [0.75; 3],
                },
                default_state: Some("minecraft:test_block".to_string()),
                fixed_state: None,
                display_offset: Some(DisplayOffsetSpec {
                    source: NbtPath::parse("DisplayOffset").unwrap(),
                    default: 8,
                }),
                centered: false,
            }],
        };
        let root = crate::Transform::scale([1.0 / 16.0; 3]);
        let output = build_attachments(
            &entity,
            &EntityState::Default,
            &parts,
            &BTreeMap::new(),
            Some(&snapshot),
            None,
            None,
            root,
            0,
            0,
            4903,
        );
        assert_eq!(output.attachments, 1);
        assert!(!output.missing_block);
        assert_eq!(output.quads.len(), 6);

        let positions = output
            .quads
            .iter()
            .flat_map(|quad| quad.positions)
            .collect::<Vec<_>>();
        let min = |axis: usize| {
            positions
                .iter()
                .map(|position| position[axis])
                .fold(f64::INFINITY, f64::min)
        };
        let max = |axis: usize| {
            positions
                .iter()
                .map(|position| position[axis])
                .fold(f64::NEG_INFINITY, f64::max)
        };
        assert!((min(0) + 0.375).abs() < 1e-9, "min x {}", min(0));
        assert!((max(0) - 0.375).abs() < 1e-9, "max x {}", max(0));
        // The saved offset 10 raises the block 2/16 before the 0.75 scale.
        assert!((min(1) - 0.09375).abs() < 1e-9, "min y {}", min(1));
        assert!((max(1) - 0.84375).abs() < 1e-9, "max y {}", max(1));

        let mut saved_data = NbtCompound::default();
        saved_data.insert(
            "DisplayState".to_string(),
            NbtValue::String("minecraft:saved_block".to_string()),
        );
        saved_data.insert("DisplayOffset".to_string(), NbtValue::Int(10));
        let saved = Entity {
            data: saved_data,
            ..entity
        };
        let output = build_attachments(
            &saved,
            &EntityState::Default,
            &parts,
            &BTreeMap::new(),
            Some(&snapshot),
            None,
            None,
            root,
            0,
            0,
            4903,
        );
        assert_eq!(output.quads.len(), 6);
        let saved_max_y = output
            .quads
            .iter()
            .flat_map(|quad| quad.positions)
            .map(|position| position[1])
            .fold(f64::NEG_INFINITY, f64::max);
        // The saved half-height model ends at 0.5 rather than the default cube top.
        assert!(
            (saved_max_y - (0.09375 + 0.5 * 0.75)).abs() < 1e-9,
            "saved max y {saved_max_y}"
        );
    }
}
