use crate::equipment::{EQUIPMENT_ASSETS, armor_slot, equippable_asset};
use crate::{EntityVariant, ModelBox, ModelFamily, ModelPart, VariantModel};
use blockscope_nbt::NbtValue;
use blockscope_scene::Entity;
use std::sync::Arc;

pub(super) fn apply(
    entity: &Entity,
    data_version: i32,
    family: &mut Arc<ModelFamily>,
    variant: &mut Arc<EntityVariant>,
) {
    if !uses_wing_layer(&entity.id, data_version) {
        return;
    }
    let Some((_, stack)) = armor_slot(entity, "chest", 2) else {
        return;
    };
    let asset = equippable_asset(stack, data_version, "chest", || {
        matches!(stack.get("id"), Some(NbtValue::String(id)) if matches!(id.as_str(), "elytra" | "minecraft:elytra"))
            .then_some("elytra")
    });
    if asset != Some("elytra") {
        return;
    }

    let baby = matches!(variant.id.as_str(), "baby" | "small");
    let VariantModel::Parts(parts) = &mut Arc::make_mut(variant).model else {
        return;
    };
    let legacy = data_version < EQUIPMENT_ASSETS;
    let texture = parts.textures.len();
    parts.textures.push(if legacy {
        "entity/elytra".into()
    } else {
        "entity/equipment/wings/elytra".into()
    });
    let family = Arc::make_mut(family);
    family.texture_sizes.insert(texture, [64, 32]);
    // The pre-1.21.2 renderer scales also affect its wings. Later releases
    // bake these scales into the body/armor layers, separately from the wings.
    let root_scale = match (legacy, entity.id.as_str()) {
        (true, "minecraft:wither_skeleton") => 1.2 / parts.scale,
        (true, "minecraft:husk") => 1.0625 / parts.scale,
        _ => 1.0,
    };
    add_wings(family, baby, legacy, root_scale, texture);
}

fn uses_wing_layer(id: &str, data_version: i32) -> bool {
    match id {
        // ArmorStandRenderer installs its own layer. The other renderers
        // here inherit it from HumanoidMobRenderer, except AvatarRenderer.
        "minecraft:armor_stand"
        | "minecraft:skeleton"
        | "minecraft:stray"
        | "minecraft:wither_skeleton"
        | "minecraft:zombie"
        | "minecraft:husk"
        | "minecraft:drowned"
        | "minecraft:zombie_villager"
        | "minecraft:piglin"
        | "minecraft:piglin_brute"
        | "minecraft:zombified_piglin" => true,
        "minecraft:bogged" => data_version >= 3837,
        "minecraft:parched" => data_version >= 4671,
        "minecraft:mannequin" => data_version >= 4554,
        _ => false,
    }
}

fn add_wings(family: &mut ModelFamily, baby: bool, legacy: bool, root_scale: f32, texture: usize) {
    // ElytraLayer/WingsLayer translate back by 2 px, then pose an independent
    // model. Preserve the unscaled wing boxes for UVs.
    let (scale, height) = match (baby, legacy) {
        (false, _) => (1.0, 24.0),
        (true, true) => (0.5, 12.0),
        // The baked ELYTRA_BABY model has a root at vanilla y=12.008.
        (true, false) => (0.5, 11.992),
    };
    let scale = scale * root_scale;
    let y = height * root_scale;
    let z = 2.0 * root_scale;
    for (name, side, mirror) in [
        ("armor_chest_elytra_left_wing", 1.0, false),
        ("armor_chest_elytra_right_wing", -1.0, true),
    ] {
        let x = side * 5.0 * scale;
        family.parts.push(ModelPart {
            name: name.into(),
            pivot: [x, y, z],
            rotation: [-15.0, 0.0, side * 15.0],
            scale: [scale; 3],
            children: Vec::new(),
            boxes: vec![ModelBox {
                from: [x - if mirror { 0.0 } else { 10.0 }, y - 20.0, z],
                to: [x + if mirror { 10.0 } else { 0.0 }, y, z + 2.0],
                uv: [22.0, 0.0],
                uv_scale: [1.0; 2],
                visible_faces: [true; 6],
                texture,
                inflate: 1.0,
                mirror,
                layer: None,
                visible_when: None,
            }],
            visible_when: None,
        });
    }
}
