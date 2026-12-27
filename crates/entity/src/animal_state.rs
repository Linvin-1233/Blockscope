use crate::animal_historical::{COMPANIONS_1_21_10, COMPANIONS_1_21_11, autumn_companion_baby};
use crate::{EntityVariant, ModelBox, ModelFamily, ModelPart, ResolvedPose, Tint, VariantModel};
use blockscope_nbt::NbtValue;
use blockscope_scene::Entity;
use std::collections::BTreeSet;
use std::sync::Arc;

#[path = "animal_small_pose.rs"]
mod animal_small_pose;

#[path = "historical_companions.rs"]
mod historical_companions;

#[path = "historical_rabbit.rs"]
mod historical_rabbit;

#[path = "llama_decor.rs"]
mod llama_decor;

/// Data version that introduced the 26.2 wolf, cat and fox catalog entries.
const COMPANIONS_26_2: i32 = 4786;
const COMPANIONS_1_20_1: i32 = 3465;

/// `DyeColor.getTextureDiffuseColor`, indexed by the saved dye id. Collars and
/// the sheep undercoat use this palette; the wool layer uses `sheep_wool_color`.
const TEXTURE_DYE_COLORS: [u32; 16] = [
    0xf9fffe, 0xf9801d, 0xc74ebd, 0x3ab3da, 0xfed83d, 0x80c71f, 0xf38baa, 0x474f52, 0x9d9d97,
    0x169c9c, 0x8932b8, 0x3c44aa, 0x835432, 0x5e7c16, 0xb02e26, 0x1d1d21,
];

/// `Wolf.DEFAULT_COLLAR_COLOR` and `Cat.DEFAULT_COLLAR_COLOR`.
const DEFAULT_COLLAR_DYE: usize = 14;

/// Registered 26.2 `wolf_variant` ids; `pale` is the registry default.
const WOLF_VARIANTS: &[&str] = &[
    "pale", "spotted", "snowy", "black", "ashen", "rusty", "woods", "chestnut", "striped",
];

pub(crate) fn apply(
    entity: &Entity,
    data_version: i32,
    builtin: bool,
    family: &mut Arc<ModelFamily>,
    variant: &mut Arc<EntityVariant>,
    pose: &mut ResolvedPose,
    code_paths: &mut BTreeSet<&'static str>,
) {
    if builtin {
        if historical_companions::apply(entity, data_version, family, variant, pose, code_paths) {
            return;
        }
        crate::animal_historical::prepare(entity, data_version, family, variant, pose);
    }
    apply_saved_pose(entity, data_version, builtin, &family.id, pose);
    animal_small_pose::apply(entity, data_version, &family.id, &variant.id, pose);
    apply_saved_textures(entity, data_version, family, variant, builtin);
    historical_rabbit::apply(entity, data_version, builtin, &family.id, variant, pose);
    let modern_wolf = builtin
        && historical_companions::modern_wolf(entity, data_version)
        && matches!(family.id.as_str(), "wolf_adult" | "wolf_baby");
    if modern_wolf {
        historical_companions::apply_wolf_tail(entity, data_version, pose, code_paths);
    }
    crate::animal_equipment::apply(entity, data_version, family, variant, pose, builtin);
    if modern_wolf {
        historical_companions::separate_wolf_overlays(&mut Arc::make_mut(family).parts);
    }
    if builtin {
        crate::animal_historical::spring_leg_uvs(entity, data_version, family);
    }
    llama_decor::apply(entity, data_version, family, variant);
    crate::animal_attachments::apply(entity, data_version, family, variant, pose);
}

/// Top-level NBT keys this module reads for the given entity.
pub(crate) fn consumed_paths(
    entity: &Entity,
    data_version: i32,
    builtin: bool,
) -> &'static [&'static str] {
    if animal_small_pose::uses_bee_pose(entity, data_version) {
        return &["OnGround"];
    }
    if builtin && let Some(paths) = historical_companions::consumed_paths(entity, data_version) {
        return paths;
    }
    let baby = integer(entity.data.get("Age")).is_some_and(|age| age < 0);
    if baby && data_version == COMPANIONS_1_21_10 && entity.id == "minecraft:wolf" {
        return &[
            "Sitting",
            "Owner",
            "variant",
            "AngerTime",
            "CollarColor",
            "equipment",
        ];
    }
    if data_version < COMPANIONS_26_2
        && !matches!(
            data_version,
            COMPANIONS_1_20_1 | COMPANIONS_1_21_10 | COMPANIONS_1_21_11
        )
        && baby
    {
        // Keep Sitting visible in the audit for unverified baby poses.
        match entity.id.as_str() {
            "minecraft:cat" => return &["CollarColor", "Owner"],
            "minecraft:wolf" => return &["Owner", "AngerTime", "CollarColor"],
            _ => {}
        }
    }
    let reads_mount_equipment = data_version >= COMPANIONS_26_2
        || (builtin
            && (data_version == COMPANIONS_1_21_11 || (3463..=3465).contains(&data_version)));
    match entity.id.as_str() {
        "minecraft:wolf"
            if data_version >= COMPANIONS_26_2 || data_version == COMPANIONS_1_21_11 =>
        {
            &[
                "Sitting",
                "Owner",
                "variant",
                "anger_end_time",
                "AngerTime",
                "CollarColor",
                "equipment",
                "body_armor_item",
                "BodyArmorItem",
            ]
        }
        "minecraft:wolf" => &["Sitting", "Owner", "AngerTime", "CollarColor"],
        "minecraft:cat" => &["Sitting", "CollarColor", "Owner"],
        "minecraft:rabbit" if builtin && (3578..=4556).contains(&data_version) => {
            &["CustomName", "RabbitType"]
        }
        "minecraft:fox" if data_version >= COMPANIONS_26_2 => &[
            "Sitting",
            "Sleeping",
            "Crouching",
            "Type",
            "HandItems",
            "equipment",
        ],
        "minecraft:fox" if (3463..=3465).contains(&data_version) => {
            &["Sitting", "Sleeping", "Type", "HandItems"]
        }
        "minecraft:fox" => &["Sitting", "Sleeping", "Crouching", "Type"],
        "minecraft:dolphin" if (3463..=3465).contains(&data_version) => {
            &["HandItems", "LeftHanded"]
        }
        "minecraft:dolphin" if data_version >= COMPANIONS_26_2 => &["HandItems", "equipment"],
        "minecraft:pig" | "minecraft:strider"
            if reads_mount_equipment
                || (builtin
                    && (crate::animal_historical::shared_layer(entity, data_version)
                        || crate::animal_equipment::uses_legacy_pig_saddle(
                            entity,
                            data_version,
                        ))) =>
        {
            &["Saddle", "equipment"]
        }
        "minecraft:horse" if reads_mount_equipment => &[
            "SaddleItem",
            "ArmorItem",
            "body_armor_item",
            "equipment",
            "Passengers",
        ],
        "minecraft:camel"
        | "minecraft:donkey"
        | "minecraft:mule"
        | "minecraft:skeleton_horse"
        | "minecraft:zombie_horse"
            if reads_mount_equipment =>
        {
            &["SaddleItem", "equipment", "Passengers"]
        }
        "minecraft:armadillo"
            if (data_version >= COMPANIONS_26_2
                || (builtin && crate::animal_historical::shared_layer(entity, data_version)))
                && matches!(entity.data.get("state"), Some(NbtValue::String(state)) if matches!(state.as_str(), "idle" | "rolling" | "scared" | "unrolling")) =>
        {
            &["state"]
        }
        "minecraft:goat" => &["HasLeftHorn", "HasRightHorn"],
        "minecraft:llama" | "minecraft:trader_llama" => llama_decor::consumed_paths(data_version),
        "minecraft:mooshroom" => &["Type"],
        "minecraft:sheep" => &["Color", "CustomName"],
        _ => &[],
    }
}

fn apply_saved_pose(
    entity: &Entity,
    data_version: i32,
    builtin: bool,
    family: &str,
    pose: &mut ResolvedPose,
) {
    if crate::animal_late_land::apply_pose(entity, data_version, builtin, family, pose) {
        return;
    }
    if builtin && entity.id == "minecraft:camel" && (3578..=4556).contains(&data_version) {
        pose.pitch = pose.pitch.clamp(-25.0, 45.0);
    }
    if entity.id == "minecraft:goat" {
        for (key, part) in [("HasLeftHorn", "left_horn"), ("HasRightHorn", "right_horn")] {
            if matches!(entity.data.get(key), Some(NbtValue::Byte(0))) {
                pose.hidden_parts.insert(part.into());
            }
        }
    }
    let baby = family.ends_with("_baby");
    if family.ends_with("_baby_legacy") {
        match entity.id.as_str() {
            "minecraft:cat" if data_version == COMPANIONS_1_20_1 && flag(entity, "Sitting") => {
                // CatModel offsets the head before AgeableListModel scales its group by 0.75.
                historical_kitten_sitting([0.0, 2.475, 0.75], pose);
            }
            "minecraft:wolf" if data_version == COMPANIONS_1_20_1 && flag(entity, "Sitting") => {
                historical_wolf_pup_sitting(entity, data_version, pose);
            }
            "minecraft:fox" if (3463..=3465).contains(&data_version) => {
                fox_legacy_baby(entity, pose);
            }
            _ => {}
        }
        return;
    }
    let autumn_baby = autumn_companion_baby(entity, data_version, family);
    let historical_baby = autumn_baby || (baby && data_version == COMPANIONS_1_21_11);
    match entity.id.as_str() {
        "minecraft:wolf" if historical_baby && flag(entity, "Sitting") => {
            historical_wolf_pup_sitting(entity, data_version, pose);
        }
        "minecraft:cat" if historical_baby && flag(entity, "Sitting") => {
            historical_kitten_sitting([0.0, 1.65, 0.5], pose);
        }
        "minecraft:wolf" if autumn_baby => {
            pose.part_rotations.insert(
                "tail".into(),
                [historical_wolf_tail_pitch(entity, data_version), 0.0, 0.0],
            );
        }
        "minecraft:cat" if autumn_baby => {
            // At zero walk speed FelineModel still rotates the second tail segment.
            pose.part_rotations
                .insert("tail2".into(), [-99.0, 0.0, 0.0]);
        }
        "minecraft:wolf" if flag(entity, "Sitting") => wolf_sitting(baby, pose),
        "minecraft:cat" if flag(entity, "Sitting") => cat_sitting(baby, pose),
        // FoxModel.setupAnim tests crouching before sleeping and sitting.
        "minecraft:fox" if data_version >= COMPANIONS_26_2 && flag(entity, "Crouching") => {
            fox_crouching(baby, pose)
        }
        "minecraft:fox" if flag(entity, "Sleeping") => fox_sleeping(baby, pose),
        "minecraft:fox" if flag(entity, "Sitting") => fox_sitting(baby, pose),
        _ => {}
    }
}

/// Saved state that only changes which texture or layer is drawn.
fn apply_saved_textures(
    entity: &Entity,
    data_version: i32,
    family: &mut Arc<ModelFamily>,
    variant: &mut Arc<EntityVariant>,
    builtin: bool,
) {
    match entity.id.as_str() {
        "minecraft:wolf" if data_version >= COMPANIONS_26_2 => {
            wolf_textures(
                entity,
                wolf_angry(entity),
                family.id.contains("_baby"),
                variant,
            );
            collar_tint(entity, variant);
        }
        "minecraft:wolf" if builtin && autumn_companion_baby(entity, data_version, &family.id) => {
            wolf_textures(entity, legacy_wolf_angry(entity), false, variant);
            collar_tint(entity, variant);
        }
        "minecraft:cat" if data_version >= COMPANIONS_26_2 => collar_tint(entity, variant),
        "minecraft:fox"
            if data_version >= COMPANIONS_26_2
                || (builtin && (data_version == 4671 || (3463..=3465).contains(&data_version))) =>
        {
            fox_textures(entity, &family.id, variant)
        }
        "minecraft:sheep" => sheep_layers(entity, data_version, family, variant, builtin),
        _ => {}
    }
}

fn flag(entity: &Entity, key: &str) -> bool {
    matches!(entity.data.get(key), Some(NbtValue::Byte(value)) if *value != 0)
}

fn integer(value: Option<&NbtValue>) -> Option<i64> {
    match value? {
        NbtValue::Byte(value) => Some(i64::from(*value)),
        NbtValue::Short(value) => Some(i64::from(*value)),
        NbtValue::Int(value) => Some(i64::from(*value)),
        NbtValue::Long(value) => Some(*value),
        _ => None,
    }
}

fn hex(color: u32) -> String {
    format!("{color:06x}")
}

/// `None` means the tag is absent or not an integer, so the entity default
/// applies; a present id outside the registered range decodes to white, the
/// first `DyeColor`.
fn saved_dye(value: Option<&NbtValue>) -> Option<usize> {
    let value = integer(value)?;
    Some(
        usize::try_from(value)
            .ok()
            .filter(|index| *index < TEXTURE_DYE_COLORS.len())
            .unwrap_or(0),
    )
}

fn texture_dye_color(index: usize) -> u32 {
    TEXTURE_DYE_COLORS[index]
}

/// `ColorLerper.Type.SHEEP.getColor`: white wool is a fixed light grey and every
/// other dye is its texture diffuse colour scaled by 0.75.
fn sheep_wool_color(index: usize) -> u32 {
    if index == 0 {
        return 0xe6e6e6;
    }
    let diffuse = TEXTURE_DYE_COLORS[index];
    let channel = |shift: u32| -> u32 {
        let value = (diffuse >> shift) & 0xff;
        (value as f32 * 0.75).floor().clamp(0.0, 255.0) as u32
    };
    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

/// `EntityRenderer.checkMagicName` compares the plain text of `CustomName`.
fn custom_name(entity: &Entity) -> Option<String> {
    match entity.data.get("CustomName")? {
        NbtValue::String(text) => Some(text.clone()),
        NbtValue::Compound(component) => match component.get("text") {
            Some(NbtValue::String(text)) => Some(text.clone()),
            _ => None,
        },
        _ => None,
    }
}

/// `WolfCollarLayer` and `CatCollarLayer` tint with
/// `DyeColor.getTextureDiffuseColor`, not with the wool palette, and the collar
/// colour falls back to the entity default when `CollarColor` is absent.
fn collar_tint(entity: &Entity, variant: &mut Arc<EntityVariant>) {
    let VariantModel::Parts(parts) = &mut Arc::make_mut(variant).model else {
        return;
    };
    let Some(slot) = parts
        .textures
        .iter()
        .position(|path| path.contains("collar"))
    else {
        return;
    };
    if parts.texture_tints.len() <= slot {
        parts.texture_tints.resize(slot + 1, None);
    }
    parts.texture_tints[slot] = Some(collar_color(entity));
}

pub(crate) fn collar_color(entity: &Entity) -> Tint {
    let index = saved_dye(entity.data.get("CollarColor")).unwrap_or(DEFAULT_COLLAR_DYE);
    Tint::Fixed {
        color: hex(texture_dye_color(index)),
    }
}

/// `Wolf.getTexture` picks the tame coat first, then the angry coat, then the
/// wild coat. The dedicated baby sprites are only used by the modern model.
fn wolf_textures(
    entity: &Entity,
    angry: bool,
    baby_texture: bool,
    variant: &mut Arc<EntityVariant>,
) {
    let VariantModel::Parts(parts) = &mut Arc::make_mut(variant).model else {
        return;
    };
    if parts.textures.is_empty() {
        return;
    }
    let tame = entity.data.get("Owner").is_some();
    let mut path = match wolf_variant(entity) {
        "pale" => "entity/wolf/wolf".to_string(),
        other => format!("entity/wolf/wolf_{other}"),
    };
    if tame {
        path.push_str("_tame");
    } else if angry {
        path.push_str("_angry");
    }
    if baby_texture {
        path.push_str("_baby");
    }
    parts.textures[0] = path;
    parts
        .texture_selectors
        .retain(|selector| selector.slot != 0);
}

fn wolf_variant(entity: &Entity) -> &'static str {
    let Some(NbtValue::String(saved)) = entity.data.get("variant") else {
        return "pale";
    };
    let saved = saved.strip_prefix("minecraft:").unwrap_or(saved);
    WOLF_VARIANTS
        .iter()
        .copied()
        .find(|known| *known == saved)
        .unwrap_or("pale")
}

/// `NeutralMob.isAngry` needs the world game time, which an offline render does
/// not have; a saved timer that has not been reset to zero is treated as live,
/// matching the bee anger handling already in the catalog.
fn wolf_angry(entity: &Entity) -> bool {
    match integer(entity.data.get("anger_end_time")) {
        Some(end) => end > 0,
        None => legacy_wolf_angry(entity),
    }
}

fn legacy_wolf_angry(entity: &Entity) -> bool {
    integer(entity.data.get("AngerTime")).is_some_and(|ticks| ticks > 0)
}

/// `FoxRenderer.getTextureLocation` swaps to the closed-eye coat while sleeping.
fn fox_textures(entity: &Entity, family: &str, variant: &mut Arc<EntityVariant>) {
    let VariantModel::Parts(parts) = &mut Arc::make_mut(variant).model else {
        return;
    };
    if parts.textures.is_empty() {
        return;
    }
    let snow = matches!(entity.data.get("Type"), Some(NbtValue::String(kind)) if kind == "snow");
    let mut path = if snow {
        "entity/fox/fox_snow".to_string()
    } else {
        "entity/fox/fox".to_string()
    };
    if flag(entity, "Sleeping") {
        path.push_str("_sleep");
    }
    if family.contains("_baby") && !family.ends_with("_legacy") {
        path.push_str("_baby");
    }
    parts.textures[0] = path;
    parts
        .texture_selectors
        .retain(|selector| selector.slot != 0);
}

/// The old `Sheep.createSheepColor` palette matches `ColorLerper.Type.SHEEP`.
/// From 1.21.5, a separate undercoat redraws the base cuboids for dyed or `jeb_`
/// sheep. The historical renderer also has a dedicated baby undercoat layer.
fn sheep_layers(
    entity: &Entity,
    data_version: i32,
    family: &mut Arc<ModelFamily>,
    variant: &mut Arc<EntityVariant>,
    builtin: bool,
) {
    let historical =
        builtin && crate::animal_historical::historical_sheep(data_version, &family.id);
    let undercoat = historical || data_version >= COMPANIONS_1_21_11;
    let legacy = builtin && crate::animal_historical::legacy_farm_release(data_version);
    if !undercoat && !legacy {
        return;
    }
    let index = saved_dye(entity.data.get("Color")).unwrap_or(0);
    let color = sheep_wool_color(index);
    let baby = family.id.contains("_baby");
    let VariantModel::Parts(parts) = &mut Arc::make_mut(variant).model else {
        return;
    };
    for tint in parts.texture_tints.iter_mut().flatten() {
        if matches!(tint, Tint::Dye { path } if path.to_string() == "Color") {
            *tint = Tint::Fixed { color: hex(color) };
        }
    }
    let magic_name = custom_name(entity).as_deref() == Some("jeb_");
    if !undercoat || (baby && !historical) || (index == 0 && !magic_name) {
        return;
    }
    let slot = parts.textures.len();
    parts
        .textures
        .push("entity/sheep/sheep_wool_undercoat".into());
    parts.texture_tints.resize(slot, None);
    parts
        .texture_tints
        .push(Some(Tint::Fixed { color: hex(color) }));
    // Vanilla draws the undercoat after the coplanar base. A small offset
    // keeps the tinted texels visible under Blockscope's strict depth test.
    let inflate = if historical { 0.001 } else { 0.0 };
    overlay_boxes(&mut Arc::make_mut(family).parts, 0, slot, inflate);
}

/// Duplicate every box of one texture slot into another slot. The vanilla wool
/// undercoat layer bakes the plain sheep cuboids, so the copies must keep the
/// part names, pivots and rotations that the saved pose drives.
fn overlay_boxes(parts: &mut [ModelPart], from_slot: usize, to_slot: usize, inflate: f32) {
    for part in parts {
        let copies: Vec<ModelBox> = part
            .boxes
            .iter()
            .filter(|model_box| model_box.texture == from_slot)
            .map(|model_box| {
                let mut copy = model_box.clone();
                copy.texture = to_slot;
                copy.inflate += inflate;
                copy
            })
            .collect();
        part.boxes.extend(copies);
        overlay_boxes(&mut part.children, from_slot, to_slot, inflate);
    }
}

fn part(pose: &mut ResolvedPose, name: &str, translation: [f32; 3], rotation: [f32; 3]) {
    pose.part_translations.insert(name.into(), translation);
    pose.part_rotations.insert(name.into(), rotation);
}

// Measured from the 1.20.1, 1.21.10 and 1.21.11 renderers. The body-group
// offsets match in all three; these are before the cat's 0.8 root scale.
fn historical_kitten_sitting(head_offset: [f32; 3], pose: &mut ResolvedPose) {
    part(pose, "body", [0.0, 2.0, 2.5], [-45.0, 0.0, 0.0]);
    pose.part_translations.insert("head".into(), head_offset);
    part(pose, "tail1", [0.0, -4.0, -1.0], [-99.0, 0.0, 0.0]);
    part(pose, "tail2", [0.0, -1.0, -0.4], [-153.0, 0.0, 0.0]);
    for name in ["right_front_leg", "left_front_leg"] {
        part(pose, name, [0.0, -1.0, -1.0], [9.0, 0.0, 0.0]);
    }
    for name in ["right_hind_leg", "left_hind_leg"] {
        part(pose, name, [0.0, -1.5, -2.0], [90.0, 0.0, 0.0]);
    }
}

fn historical_wolf_pup_sitting(entity: &Entity, data_version: i32, pose: &mut ResolvedPose) {
    part(pose, "body", [0.0, -2.0, -1.0], [-45.0, 0.0, 0.0]);
    part(pose, "upper_body", [0.0, -1.0, 0.0], [-72.0, 0.0, 0.0]);
    let tail_pitch = historical_wolf_tail_pitch(entity, data_version);
    part(pose, "tail", [0.0, -4.5, -1.0], [tail_pitch, 0.0, 0.0]);
    // In 1.20.1 WolfModel shifts both front legs right before the 0.5 body-group scale.
    let left_x = if data_version == COMPANIONS_1_20_1 {
        0.005
    } else {
        -0.005
    };
    for (name, x) in [("right_front_leg", 0.005), ("left_front_leg", left_x)] {
        part(pose, name, [x, -0.5, 0.0], [27.0, 0.0, 0.0]);
    }
    for name in ["right_hind_leg", "left_hind_leg"] {
        part(pose, name, [0.0, -3.35, -2.5], [90.0, 0.0, 0.0]);
    }
}

// Wolf.getTailAngle at rest, using the full-health angle for tame wolves.
fn historical_wolf_tail_pitch(entity: &Entity, data_version: i32) -> f32 {
    let angry = if matches!(data_version, COMPANIONS_1_20_1 | COMPANIONS_1_21_10) {
        legacy_wolf_angry(entity)
    } else {
        wolf_angry(entity)
    };
    if angry {
        -88.2
    } else if entity.data.get("Owner").is_some() {
        -99.0
    } else {
        -36.0
    }
}

// 26.2 setupAnim at rest, converted from Y-down to Y-up. These baby models
// have different proportions and sitting transforms from the historical ones.
fn wolf_sitting(baby: bool, pose: &mut ResolvedPose) {
    part(
        pose,
        "body",
        [0.0, -4.0, -2.0],
        [if baby { 45.0 } else { -45.0 }, 0.0, 0.0],
    );
    if !baby {
        part(pose, "upper_body", [0.0, -2.0, 0.0], [-72.0, 0.0, 0.0]);
    }
    part(pose, "tail", [0.0, -9.0, -2.0], [-36.0, 0.0, 0.0]);
    for (name, x) in [("right_front_leg", 0.01), ("left_front_leg", -0.01)] {
        part(pose, name, [x, -1.0, 0.0], [27.0, 0.0, 0.0]);
    }
    for name in ["right_hind_leg", "left_hind_leg"] {
        part(pose, name, [0.0, -6.7, -5.0], [90.0, 0.0, 0.0]);
    }
}

fn cat_sitting(baby: bool, pose: &mut ResolvedPose) {
    if baby {
        part(pose, "body", [0.0, -1.25, 0.0], [25.0, 0.0, 0.0]);
        part(pose, "tail1", [0.0, -4.0, -0.9], [1.25, 0.0, 0.0]);
        pose.part_translations
            .insert("head".into(), [0.0, 0.0, 0.75]);
        for name in ["right_hind_leg", "left_hind_leg"] {
            part(pose, name, [0.0, 0.0, -0.9], [0.0; 3]);
        }
    } else {
        part(pose, "body", [0.0, 4.0, 5.0], [-45.0, 0.0, 0.0]);
        pose.part_translations
            .insert("head".into(), [0.0, 3.3, 1.0]);
        part(pose, "tail1", [0.0, -8.0, -2.0], [-99.0, 0.0, 0.0]);
        part(pose, "tail2", [0.0, -2.0, -0.8], [-153.0, 0.0, 0.0]);
        for name in ["right_front_leg", "left_front_leg"] {
            part(pose, name, [0.0, -2.0, -2.0], [9.0, 0.0, 0.0]);
        }
        for name in ["right_hind_leg", "left_hind_leg"] {
            part(pose, name, [0.0, -3.0, -4.0], [90.0, 0.0, 0.0]);
        }
    }
}

/// `FoxModel.setCrouchingPose` with the settled `crouchAmount` of 1 and
/// `ageInTicks` of 0, so `cos(ageInTicks) * 0.05` is exactly 0.05 rad. The adult
/// model lowers the body by the full crouch amount; the baby model lowers it by
/// a sixth and uses `getAgeScale()` (0.5) for the head.
fn fox_crouching(baby: bool, pose: &mut ResolvedPose) {
    let head_drop = if baby { -0.5 } else { -1.0 };
    let body_drop = if baby { -0.166666 } else { -1.0 };
    let body_x = if baby { -6.0 } else { -96.0 };
    pose.part_translations
        .insert("head".into(), [0.0, head_drop, 0.0]);
    part(pose, "body", [0.0, body_drop, 0.0], [body_x, 2.864789, 0.0]);
    for name in ["right_front_leg", "left_front_leg"] {
        part(pose, name, [0.0; 3], [0.0, 0.0, -1.432394]);
    }
    for name in ["right_hind_leg", "left_hind_leg"] {
        part(pose, name, [0.0; 3], [0.0, 0.0, -2.864789]);
    }
    // FoxModel.setupAnim skips the head look rotation while crouching.
    pose.head_part = None;
}

fn fox_sitting(baby: bool, pose: &mut ResolvedPose) {
    if baby {
        part(pose, "body", [0.0, -3.0, -4.5], [55.0, 0.0, 0.0]);
        part(pose, "tail", [0.0, 0.6, -2.0], [-55.0, 0.0, 0.0]);
        pose.part_translations
            .insert("head".into(), [0.0, 0.75, 0.0]);
        for (prefix, x) in [("right", 0.01), ("left", -0.01)] {
            part(
                pose,
                &format!("{prefix}_front_leg"),
                [x, 0.0, -1.5],
                [15.0, 0.0, 0.0],
            );
            part(
                pose,
                &format!("{prefix}_hind_leg"),
                [x, 0.0, -3.75],
                [0.0; 3],
            );
        }
    } else {
        part(pose, "body", [0.0, 7.0, 3.0], [-30.0, 0.0, 0.0]);
        part(pose, "tail", [0.0, 0.0, -1.0], [-45.0, 0.0, 0.0]);
        pose.part_translations
            .insert("head".into(), [0.0, 6.5, 2.75]);
        for name in ["right_front_leg", "left_front_leg"] {
            part(pose, name, [0.0; 3], [15.0, 0.0, 0.0]);
        }
        for name in ["right_hind_leg", "left_hind_leg"] {
            part(pose, name, [0.0, -4.0, -0.25], [75.0, 0.0, 0.0]);
        }
    }
}

/// Local 1.20.1 FoxModel (fbh) has explicit young-only sleeping body Z and
/// sitting head positions. AgeableListModel then scales head offsets by 0.75
/// and body offsets by 0.5; rotations must not be scaled with the cuboids.
fn fox_legacy_baby(entity: &Entity, pose: &mut ResolvedPose) {
    if flag(entity, "Sleeping") {
        part(pose, "body", [0.0, -2.5, 2.0], [-90.0, 0.0, 90.0]);
        part(pose, "tail", [0.0; 3], [125.0, 0.0, 0.0]);
        part(pose, "head", [1.5, -2.2425, 0.0], [0.0, -120.0, -2.604354]);
        pose.head_part = None;
        for name in [
            "right_front_leg",
            "left_front_leg",
            "right_hind_leg",
            "left_hind_leg",
        ] {
            pose.hidden_parts.insert(name.into());
        }
    } else if flag(entity, "Sitting") {
        part(pose, "body", [0.0, 3.5, 1.5], [-30.0, 0.0, 0.0]);
        part(pose, "tail", [0.0, 0.0, -0.5], [-45.0, 0.0, 0.0]);
        pose.part_translations
            .insert("head".into(), [0.0, 2.625, -0.5625]);
        for name in ["right_front_leg", "left_front_leg"] {
            part(pose, name, [0.0; 3], [15.0, 0.0, 0.0]);
        }
        for name in ["right_hind_leg", "left_hind_leg"] {
            part(pose, name, [0.0, -2.0, -0.125], [75.0, 0.0, 0.0]);
        }
    }
}

fn fox_sleeping(baby: bool, pose: &mut ResolvedPose) {
    let (body_translation, body_x, tail_translation, tail_x, head_translation) = if baby {
        (
            [-1.5, -1.5, -1.5],
            10.0,
            [-0.7, -0.9, 0.6],
            125.0,
            [-2.0, -2.8, -4.0],
        )
    } else {
        ([0.0, -5.0, 0.0], -90.0, [0.0; 3], 150.0, [2.0, -2.99, 0.0])
    };
    part(pose, "body", body_translation, [body_x, 0.0, 90.0]);
    part(pose, "tail", tail_translation, [tail_x, 0.0, 0.0]);
    part(pose, "head", head_translation, [0.0, -120.0, -2.604354]);
    pose.head_part = None;
    for name in [
        "right_front_leg",
        "left_front_leg",
        "right_hind_leg",
        "left_hind_leg",
    ] {
        pose.hidden_parts.insert(name.into());
    }
}
