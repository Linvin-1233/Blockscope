use crate::equipment::nonempty_stack;
use crate::{
    EntityVariant, ModelFamily, ModelPart, NbtPath, PartsVariant, ResolvedPose, Tint, VariantModel,
};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;
use serde::Deserialize;
use std::collections::BTreeSet;
use std::sync::{Arc, LazyLock};

#[path = "historical_equines.rs"]
mod historical_equines;

impl crate::EntityCatalog {
    /// Exact field reads for audited built-in historical equines.
    ///
    /// `None` leaves the caller's ordinary coverage rules in place. `Passengers`
    /// indicates a list-length read; its individual entries remain unchecked.
    pub fn equine_consumed_paths(
        &self,
        entity: &Entity,
        data_version: i32,
    ) -> Option<BTreeSet<String>> {
        if !self.is_builtin() {
            return None;
        }
        historical_equines::consumed_paths(entity, data_version)
    }
}

pub(crate) fn record_stack_paths(paths: &mut BTreeSet<String>, key: &str, stack: &NbtCompound) {
    paths.insert(format!("{key}.id"));
    // Match nonempty_stack's precedence when both spellings are present.
    if stack.get("count").is_some() {
        paths.insert(format!("{key}.count"));
    } else if stack.get("Count").is_some() {
        paths.insert(format!("{key}.Count"));
    }
}

// The companion/mount families below are independently audited against the
// supplied 26.2 jar. Do not apply their layers to a legacy family by resemblance.
const MODERN_MODELS: i32 = 4786;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Layers {
    schema_version: u32,
    families: Vec<ModelFamily>,
}

fn layer(id: &str) -> &'static ModelFamily {
    if id.ends_with("_1_21_11") {
        return crate::animal_historical::layer(id);
    }
    static LAYERS: LazyLock<Vec<ModelFamily>> = LazyLock::new(|| {
        [
            include_str!("../data/models/animal/equipment_saddles.json"),
            include_str!("../data/models/animal/equipment_armor.json"),
            include_str!("../data/models/animal/equipment_companions.json"),
            include_str!("../data/models/animal/equipment_legacy_saddles.json"),
            include_str!("../data/models/animal/equipment_legacy_horses.json"),
            include_str!("../data/models/animal/historical_equines.json"),
        ]
        .into_iter()
        .flat_map(|json| {
            let layers: Layers = serde_json::from_str(json).expect("audited animal layers");
            assert_eq!(layers.schema_version, 1);
            layers.families
        })
        .collect()
    });
    LAYERS
        .iter()
        .find(|family| family.id == id)
        .expect("known animal layer")
}

pub(crate) fn uses_legacy_pig_saddle(entity: &Entity, version: i32) -> bool {
    entity.id == "minecraft:pig" && crate::animal_historical::legacy_farm_release(version)
}

pub(crate) fn apply(
    entity: &Entity,
    data_version: i32,
    family: &mut Arc<ModelFamily>,
    variant: &mut Arc<EntityVariant>,
    pose: &mut ResolvedPose,
    is_builtin: bool,
    code_paths: &mut BTreeSet<&'static str>,
) {
    if is_builtin && historical_equines::apply(entity, data_version, family, variant, pose) {
        return;
    }
    if is_builtin
        && ((3463..=3465).contains(&data_version) || uses_legacy_pig_saddle(entity, data_version))
    {
        legacy_saddles(entity, family, variant, pose);
        return;
    }
    let historical = is_builtin && crate::animal_historical::shared_layer(entity, data_version);
    if is_builtin
        && entity.id == "minecraft:armadillo"
        && (historical || data_version >= MODERN_MODELS)
    {
        armadillo_shell(entity, historical, family, pose, code_paths);
        return;
    }
    let autumn_baby = is_builtin
        && crate::animal_historical::autumn_companion_baby(entity, data_version, &family.id);
    if autumn_baby
        && entity.id == "minecraft:wolf"
        && let VariantModel::Parts(parts) = &mut Arc::make_mut(variant).model
    {
        // WolfCollarLayer redraws the same model. Lift the collar just enough
        // to remain visible in the strict depth test, before appending armor.
        materialize_overlays_with_inflate(family, parts, 0.001);
    }
    if (is_builtin && data_version == 4671) || historical || autumn_baby {
        historical_equipment(entity, family, variant, pose);
        return;
    }
    if data_version < MODERN_MODELS || family.id.contains("legacy") {
        return;
    }
    let baby = family.id.contains("_baby");
    if entity.id == "minecraft:cat" && baby && entity.data.get("Owner").is_some() {
        let VariantModel::Parts(parts) = &mut Arc::make_mut(variant).model else {
            return;
        };
        append_layer(
            family,
            parts,
            pose,
            "cat_baby_collar",
            "collar",
            "entity/cat/cat_collar_baby".into(),
            Some(crate::animal_state::collar_color(entity)),
            entity,
        );
        return;
    }
    if baby {
        // Every audited saddle/armor renderer supplies a null baby model.
        return;
    }
    let species = entity.id.strip_prefix("minecraft:").unwrap_or("");
    if matches!(
        species,
        "pig"
            | "strider"
            | "camel"
            | "horse"
            | "donkey"
            | "mule"
            | "skeleton_horse"
            | "zombie_horse"
    ) && saddled(entity)
    {
        let VariantModel::Parts(parts) = &mut Arc::make_mut(variant).model else {
            return;
        };
        materialize_overlays(family, parts);
        append_layer(
            family,
            parts,
            pose,
            &format!("{species}_saddle"),
            "saddle",
            format!("entity/equipment/{species}_saddle/saddle"),
            None,
            entity,
        );
    }
    if species == "horse" {
        horse_armor(entity, family, variant, pose, "horse_armor");
    } else if species == "wolf" {
        wolf_armor(entity, family, variant, pose, "wolf_armor");
    }
}

fn historical_equipment(
    entity: &Entity,
    family: &mut Arc<ModelFamily>,
    variant: &mut Arc<EntityVariant>,
    pose: &mut ResolvedPose,
) {
    let species = entity.id.strip_prefix("minecraft:").unwrap_or("");
    let baby = family.id.contains("_baby");
    let age = if baby { "_baby" } else { "" };
    if species == "cat" && entity.data.get("Owner").is_some() {
        let VariantModel::Parts(parts) = &mut Arc::make_mut(variant).model else {
            return;
        };
        append_layer(
            family,
            parts,
            pose,
            &format!("cat{age}_collar_1_21_11"),
            "collar",
            "entity/cat/cat_collar".into(),
            Some(crate::animal_state::collar_color(entity)),
            entity,
        );
    }
    if matches!(
        species,
        "pig"
            | "strider"
            | "camel"
            | "horse"
            | "donkey"
            | "mule"
            | "skeleton_horse"
            | "zombie_horse"
    ) && saddled(entity)
    {
        let cold_pig = crate::animal_historical::cold_pig(species, variant);
        let VariantModel::Parts(parts) = &mut Arc::make_mut(variant).model else {
            return;
        };
        materialize_overlays(family, parts);
        append_layer(
            family,
            parts,
            pose,
            &format!("{species}{age}_saddle_1_21_11"),
            "saddle",
            format!("entity/equipment/{species}_saddle/saddle"),
            None,
            entity,
        );
        if cold_pig {
            // Vanilla draws the saddle over the coplanar fur. Lift its body
            // slightly so the renderer's strict depth test keeps the saddle visible.
            let body = Arc::make_mut(family)
                .parts
                .iter_mut()
                .find(|part| part.name == "animal_saddle_body")
                .expect("audited historical pig saddle body");
            body.boxes[0].inflate += 0.001;
        }
    }
    if species == "horse" {
        horse_armor(
            entity,
            family,
            variant,
            pose,
            &format!("horse{age}_armor_1_21_11"),
        );
    } else if species == "wolf" {
        wolf_armor(
            entity,
            family,
            variant,
            pose,
            &format!("wolf{age}_armor_1_21_11"),
        );
    }
}

fn legacy_saddles(
    entity: &Entity,
    family: &mut Arc<ModelFamily>,
    variant: &mut Arc<EntityVariant>,
    pose: &mut ResolvedPose,
) {
    let species = entity.id.strip_prefix("minecraft:").unwrap_or("");
    if matches!(
        species,
        "camel" | "horse" | "donkey" | "mule" | "skeleton_horse" | "zombie_horse"
    ) {
        if species != "camel" {
            // Keep each legacy renderer's exact unscaled constructor geometry.
            // These rest pivots differ from the bind layers used by newer models.
            let source = layer(&format!(
                "{species}{}_base_legacy",
                if family.id.contains("_baby") {
                    "_baby"
                } else {
                    ""
                }
            ));
            let family = Arc::make_mut(family);
            family.parts.clone_from(&source.parts);
            family.texture_size = source.texture_size;
            family.translation = source.translation;
            family.notes.clone_from(&source.notes);
            family.source_version.clone_from(&source.source_version);
        }
        // Old camel/equine saddle sprites are part of the coat atlas.
        if !saddled(entity) {
            for name in SADDLE_PARTS {
                pose.hidden_parts.insert((*name).into());
            }
        }
        let ridden = matches!(entity.data.get("Passengers"), Some(NbtValue::List(list)) if !list.values.is_empty());
        if !ridden {
            for name in ["reins", "left_saddle_line", "right_saddle_line"] {
                pose.hidden_parts.insert(name.into());
            }
        }
        if species == "horse" {
            legacy_horse_armor(entity, family, variant, pose);
        }
        return;
    }
    if !matches!(species, "pig" | "strider") || !saddled(entity) {
        return;
    }
    let baby = family.id.contains("_baby");
    let id = format!("{species}{}_saddle_legacy", if baby { "_baby" } else { "" });
    let VariantModel::Parts(parts) = &mut Arc::make_mut(variant).model else {
        return;
    };
    let texture = format!("entity/{species}/{species}_saddle");
    append_layer(family, parts, pose, &id, "saddle", texture, None, entity);
}

fn legacy_horse_armor(
    entity: &Entity,
    family: &mut Arc<ModelFamily>,
    variant: &mut Arc<EntityVariant>,
    pose: &mut ResolvedPose,
) {
    let Some(stack) = body_stack(entity) else {
        return;
    };
    let material = match item_id(stack) {
        Some("leather_horse_armor") => "leather",
        Some("iron_horse_armor") => "iron",
        Some("golden_horse_armor") => "gold",
        Some("diamond_horse_armor") => "diamond",
        _ => return,
    };
    let layer = if family.id.contains("_baby") {
        "horse_baby_armor_legacy"
    } else {
        "horse_armor_legacy"
    };
    let VariantModel::Parts(parts) = &mut Arc::make_mut(variant).model else {
        return;
    };
    materialize_overlays(family, parts);
    let tint = (material == "leather").then(|| fixed_color(dye_color(stack).unwrap_or(0xa06540)));
    append_layer(
        family,
        parts,
        pose,
        layer,
        "armor",
        format!("entity/horse/armor/horse_armor_{material}"),
        tint,
        entity,
    );
}

const SADDLE_PARTS: &[&str] = &[
    "saddle",
    "bridle",
    "reins",
    "head_saddle",
    "mouth_saddle_wrap",
    "left_saddle_mouth",
    "right_saddle_mouth",
    "left_saddle_line",
    "right_saddle_line",
];

/// On reload `inStateTicks` is zero. SCARED starts PEEK fast-forwarded by
/// exactly 50 ticks; UNROLLING starts ROLL_OUT at frame zero. These transforms
/// are independently observed setupAnim outputs, not an inferred elapsed time.
fn armadillo_shell(
    entity: &Entity,
    historical: bool,
    family: &mut Arc<ModelFamily>,
    pose: &mut ResolvedPose,
    code_paths: &mut BTreeSet<&'static str>,
) {
    let state = match entity.data.get("state") {
        Some(NbtValue::String(state))
            if matches!(state.as_str(), "idle" | "rolling" | "scared" | "unrolling") =>
        {
            code_paths.insert("state");
            state.as_str()
        }
        _ => "idle",
    };
    let unrolling = state == "unrolling";
    if state != "scared" && !unrolling {
        if historical {
            pose.hidden_parts.insert("cube".into());
        }
        return;
    }
    let family = Arc::make_mut(family);
    // Older babies scale the entire adult rig, including the built-in shell.
    // Their reload frame uses the same peek end / roll-out start as adults.
    let baby = !historical && family.id.contains("_baby");
    if !historical {
        let source = layer(if baby {
            "armadillo_baby_shell"
        } else {
            "armadillo_shell"
        });
        family.parts.extend(source.parts.clone());
    }
    let limbs = match family.parts.as_mut_slice() {
        [root] if root.name == "__jar_root__" => root.children.as_mut_slice(),
        parts => parts,
    };
    if let Some(body) = limbs.iter_mut().find(|part| part.name == "body") {
        // ModelPart.skipDraw suppresses only its own cubes, not its children.
        body.boxes.clear();
    }
    for name in ["left_hind_leg", "right_hind_leg", "tail"] {
        pose.hidden_parts.insert(name.into());
    }
    let head_translation = match (baby, unrolling) {
        (false, false) => [0.0, 0.1, 5.2],
        (false, true) => [0.0, 1.0, 5.0],
        (true, false) => [0.0, -1.9, 4.1],
        (true, true) => [0.0, -1.9, 5.0],
    };
    pose.part_translations
        .insert("head".into(), head_translation);
    pose.part_rotations.insert(
        "head".into(),
        [if unrolling { 50.0 } else { 70.0 }, 0.0, 0.0],
    );
    pose.head_part = None;
    for (name, x) in [("right_front_leg", -1.0), ("left_front_leg", 1.0)] {
        pose.part_translations.insert(
            name.into(),
            [
                x,
                if unrolling { 2.0 } else { 3.0 },
                if unrolling { 2.0 } else { 4.0 },
            ],
        );
        pose.part_rotations.insert(name.into(), [90.0, 0.0, 0.0]);
    }
}

fn saddled(entity: &Entity) -> bool {
    if entity.data.get("equipment").is_some() {
        return stack_at(entity, "equipment.saddle")
            .is_some_and(|stack| item_id(stack) == Some("saddle"));
    }
    if matches!(entity.id.as_str(), "minecraft:pig" | "minecraft:strider") {
        return matches!(entity.data.get("Saddle"), Some(NbtValue::Byte(value)) if *value != 0);
    }
    stack_at(entity, "SaddleItem").is_some_and(|stack| item_id(stack) == Some("saddle"))
}

fn stack_at<'a>(entity: &'a Entity, path: &str) -> Option<&'a NbtCompound> {
    let path = NbtPath::parse(path).expect("fixed animal equipment path");
    let value = path.get(&entity.data)?;
    if !nonempty_stack(value) {
        return None;
    }
    match value {
        NbtValue::Compound(stack) => Some(stack),
        _ => None,
    }
}

fn body_stack(entity: &Entity) -> Option<&NbtCompound> {
    if entity.data.get("equipment").is_some() {
        return stack_at(entity, "equipment.body");
    }
    if entity.id == "minecraft:horse" {
        stack_at(entity, "ArmorItem").or_else(|| stack_at(entity, "body_armor_item"))
    } else {
        stack_at(entity, "body_armor_item").or_else(|| stack_at(entity, "BodyArmorItem"))
    }
}

fn item_id(stack: &NbtCompound) -> Option<&str> {
    let NbtValue::String(id) = stack.get("id")? else {
        return None;
    };
    Some(id.strip_prefix("minecraft:").unwrap_or(id))
}

fn horse_armor(
    entity: &Entity,
    family: &mut Arc<ModelFamily>,
    variant: &mut Arc<EntityVariant>,
    pose: &mut ResolvedPose,
    layer_id: &str,
) {
    let Some(stack) = body_stack(entity) else {
        return;
    };
    let material = match item_id(stack) {
        Some("leather_horse_armor") => "leather",
        Some("iron_horse_armor") => "iron",
        Some("golden_horse_armor") => "gold",
        Some("diamond_horse_armor") => "diamond",
        Some("netherite_horse_armor") => "netherite",
        Some("copper_horse_armor") => "copper",
        _ => return,
    };
    let VariantModel::Parts(parts) = &mut Arc::make_mut(variant).model else {
        return;
    };
    materialize_overlays(family, parts);
    let tint = (material == "leather").then(|| fixed_color(dye_color(stack).unwrap_or(0xa06540)));
    append_layer(
        family,
        parts,
        pose,
        layer_id,
        "armor",
        format!("entity/equipment/horse_body/{material}"),
        tint,
        entity,
    );
    if material == "leather" {
        append_layer(
            family,
            parts,
            pose,
            layer_id,
            "armor_overlay",
            "entity/equipment/horse_body/leather_overlay".into(),
            None,
            entity,
        );
    }
}

fn wolf_armor(
    entity: &Entity,
    family: &mut Arc<ModelFamily>,
    variant: &mut Arc<EntityVariant>,
    pose: &mut ResolvedPose,
    layer_id: &str,
) {
    let Some(stack) = body_stack(entity).filter(|stack| item_id(stack) == Some("wolf_armor"))
    else {
        return;
    };
    let VariantModel::Parts(parts) = &mut Arc::make_mut(variant).model else {
        return;
    };
    append_layer(
        family,
        parts,
        pose,
        layer_id,
        "armor",
        "entity/equipment/wolf_body/armadillo_scute".into(),
        None,
        entity,
    );
    if let Some(color) = dye_color(stack) {
        append_layer(
            family,
            parts,
            pose,
            layer_id,
            "armor_overlay",
            "entity/equipment/wolf_body/armadillo_scute_overlay".into(),
            Some(fixed_color(color)),
            entity,
        );
    }
    if let Some(cracks) = wolf_cracks(stack) {
        append_layer(
            family,
            parts,
            pose,
            layer_id,
            "armor_cracks",
            format!("entity/wolf/wolf_armor_crackiness_{cracks}"),
            None,
            entity,
        );
    }
}

fn compound_value<'a>(stack: &'a NbtCompound, group: &str, key: &str) -> Option<&'a NbtValue> {
    let NbtValue::Compound(group) = stack.get(group)? else {
        return None;
    };
    group.get(key)
}

fn integer(value: &NbtValue) -> Option<i64> {
    match value {
        NbtValue::Byte(value) => Some(i64::from(*value)),
        NbtValue::Short(value) => Some(i64::from(*value)),
        NbtValue::Int(value) => Some(i64::from(*value)),
        NbtValue::Long(value) => Some(*value),
        _ => None,
    }
}

fn dye_color(stack: &NbtCompound) -> Option<u32> {
    dye_color_with_path(stack).map(|(color, _)| color)
}

fn dye_color_with_path(stack: &NbtCompound) -> Option<(u32, &'static str)> {
    let modern =
        compound_value(stack, "components", "minecraft:dyed_color").and_then(|value| match value {
            NbtValue::Compound(color) => color
                .get("rgb")
                .and_then(integer)
                .map(|rgb| (rgb, "components.minecraft:dyed_color.rgb")),
            _ => integer(value).map(|rgb| (rgb, "components.minecraft:dyed_color")),
        });
    let legacy = match compound_value(stack, "tag", "display") {
        Some(NbtValue::Compound(display)) => display
            .get("color")
            .and_then(integer)
            .map(|rgb| (rgb, "tag.display.color")),
        _ => None,
    };
    modern
        .or(legacy)
        .map(|(color, path)| (color as u32 & 0x00ff_ffff, path))
}

fn fixed_color(color: u32) -> Tint {
    Tint::Fixed {
        color: format!("{color:06x}"),
    }
}

fn wolf_cracks(stack: &NbtCompound) -> Option<&'static str> {
    if compound_value(stack, "components", "minecraft:unbreakable").is_some()
        || matches!(compound_value(stack, "tag", "Unbreakable"), Some(NbtValue::Byte(value)) if *value != 0)
    {
        return None;
    }
    let maximum = compound_value(stack, "components", "minecraft:max_damage")
        .and_then(integer)
        .unwrap_or(64);
    if maximum <= 0 {
        return None;
    }
    let damage = compound_value(stack, "components", "minecraft:damage")
        .and_then(integer)
        .or_else(|| compound_value(stack, "tag", "Damage").and_then(integer))
        .unwrap_or(0);
    let fraction = (maximum - damage.clamp(0, maximum)) as f32 / maximum as f32;
    if fraction < 0.32 {
        Some("high")
    } else if fraction < 0.69 {
        Some("medium")
    } else if fraction < 0.95 {
        Some("low")
    } else {
        None
    }
}

// Horse marking overlays are full-model passes. Freeze them onto the original
// coat before equipment is appended, so saddle/armor cubes never get repainted.
fn materialize_overlays(family: &mut Arc<ModelFamily>, parts: &mut PartsVariant) {
    materialize_overlays_with_inflate(family, parts, 0.0);
}

fn materialize_overlays_with_inflate(
    family: &mut Arc<ModelFamily>,
    parts: &mut PartsVariant,
    inflate: f32,
) {
    if parts.texture_overlays.is_empty() {
        return;
    }
    fn duplicate(
        nodes: &mut [ModelPart],
        texture: usize,
        layer: Option<blockscope_mesh::RenderLayer>,
        inflate: f32,
    ) {
        for node in nodes {
            let copies: Vec<_> = node
                .boxes
                .iter()
                .filter(|cube| cube.texture == 0)
                .map(|cube| {
                    let mut cube = cube.clone();
                    cube.texture = texture;
                    cube.layer = layer;
                    cube.inflate += inflate;
                    cube
                })
                .collect();
            node.boxes.extend(copies);
            duplicate(&mut node.children, texture, layer, inflate);
        }
    }
    let family = Arc::make_mut(family);
    for overlay in parts.texture_overlays.drain(..) {
        family
            .texture_sizes
            .insert(overlay.texture, family.texture_size);
        duplicate(&mut family.parts, overlay.texture, overlay.layer, inflate);
    }
}

#[allow(clippy::too_many_arguments)]
fn append_layer(
    family: &mut Arc<ModelFamily>,
    parts: &mut PartsVariant,
    pose: &mut ResolvedPose,
    layer_id: &str,
    prefix: &str,
    texture: String,
    tint: Option<Tint>,
    entity: &Entity,
) {
    let source = layer(layer_id);
    let slot = parts.textures.len();
    parts.textures.push(texture);
    parts.texture_tints.resize(slot, None);
    parts.texture_tints.push(tint);
    let mut nodes = source.parts.clone();
    fn rename(
        nodes: &mut [ModelPart],
        prefix: &str,
        slot: usize,
        pose: &mut ResolvedPose,
        ridden: bool,
    ) {
        for node in nodes {
            let original = node.name.clone();
            node.name = format!("animal_{prefix}_{original}");
            if let Some(offset) = pose.part_translations.get(&original).copied() {
                pose.part_translations.insert(node.name.clone(), offset);
            }
            let mut rotation = pose
                .part_rotations
                .get(&original)
                .copied()
                .unwrap_or(node.rotation);
            if pose.head_part.as_deref() == Some(original.as_str()) {
                rotation[0] -= pose.pitch;
            }
            pose.part_rotations.insert(node.name.clone(), rotation);
            if pose.hidden_parts.contains(&original)
                || (!ridden
                    && matches!(
                        original.as_str(),
                        "reins" | "left_saddle_line" | "right_saddle_line"
                    ))
            {
                pose.hidden_parts.insert(node.name.clone());
            }
            for cube in &mut node.boxes {
                cube.texture = slot;
            }
            rename(&mut node.children, prefix, slot, pose, ridden);
        }
    }
    let ridden = matches!(entity.data.get("Passengers"), Some(NbtValue::List(list)) if !list.values.is_empty());
    rename(&mut nodes, prefix, slot, pose, ridden);
    let family = Arc::make_mut(family);
    family.texture_sizes.insert(slot, source.texture_size);
    family.parts.extend(nodes);
}
