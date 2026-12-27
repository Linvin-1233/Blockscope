use crate::{EntityVariant, ModelFamily, ModelPart, ResolvedPose, VariantModel};
use blockscope_nbt::NbtValue;
use blockscope_scene::Entity;
use std::sync::Arc;

/// Saved state that changes how a monster or misc entity is drawn.
///
/// Every behaviour added here needs its own NBT-to-geometry regression and a
/// vanilla renderer reference; unverified approximations must not be added.
///
/// A static render freezes `partialTicks` at zero, so every vanilla animation
/// counter is evaluated at the saved tick with no interpolation.
pub(crate) fn apply(
    entity: &Entity,
    data_version: i32,
    builtin: bool,
    family: &mut Arc<ModelFamily>,
    variant: &mut Arc<EntityVariant>,
    pose: &mut ResolvedPose,
) {
    match entity.id.as_str() {
        "minecraft:wither" => wither(entity, variant, pose),
        "minecraft:ravager" => ravager(entity, pose),
        "minecraft:enderman" => enderman(entity, variant, pose),
        "minecraft:allay" => allay(pose),
        "minecraft:vex" => vex(entity, variant, pose),
        "minecraft:snow_golem" => snow_golem(entity, variant),
        "minecraft:ender_dragon" if builtin && (3578..=4556).contains(&data_version) => {
            historical_dragon(family, pose)
        }
        "minecraft:magma_cube" if builtin && (3578..=4556).contains(&data_version) => {
            historical_magma_cube(entity, pose)
        }
        "minecraft:arrow" | "minecraft:spectral_arrow" => {
            if entity.id == "minecraft:arrow" {
                arrow(entity, data_version, variant);
            }
            if let Some(ticks) = arrow_shake_ticks(entity, data_version) {
                pose.pitch += arrow_shake(ticks, data_version);
            }
        }
        _ => {}
    }
}

fn historical_dragon(family: &mut Arc<ModelFamily>, pose: &mut ResolvedPose) {
    // The renderer uses flight-history yaw and pitch, neither saved. Use the
    // saved yaw as the heading and keep the neutral head pose.
    pose.head_part = None;

    // With Y already converted by the baked model, mirroring Z under the
    // usual 180°−yaw root produces the dragon renderer's −yaw and X mirror.
    // Combine the renderer's +1 Z and model's −3 Z before turning, with the
    // constant +2 Y model offset and the renderer's 1.501 origin.
    let family = Arc::make_mut(family);
    let name = "dragon_renderer_origin".to_owned();
    pose.part_translations
        .insert(name.clone(), [0.0, 32.016, 32.0]);
    family.parts = vec![ModelPart {
        name,
        pivot: [0.0; 3],
        rotation: [0.0; 3],
        scale: [1.0, 1.0, -1.0],
        children: std::mem::take(&mut family.parts),
        boxes: Vec::new(),
        visible_when: None,
    }];
}

/// Static EnderDragonRenderer state from the versioned vanilla save format.
#[derive(Clone, Copy)]
pub struct DragonRenderState {
    pub additive_eyes: bool,
    pub dissolve_mask: bool,
    pub death_ticks: Option<i32>,
}

pub fn dragon_render_state(entity: &Entity, version: i32) -> Option<DragonRenderState> {
    if entity.id != "minecraft:ender_dragon"
        || !matches!(
            version,
            3463 | 3465
                | 3578
                | 3698
                | 3700
                | 3837
                | 3839
                | 3953
                | 3955
                | 4080
                | 4082
                | 4189
                | 4325
                | 4435
                | 4438
                | 4440
                | 4554
                | 4556
                | 4671
                | 4786
                | 4788
                | 4790
                | 4903
                | 5023
        )
    {
        return None;
    }
    let death_ticks = match entity.data.get("DragonDeathTime") {
        Some(NbtValue::Int(ticks)) => Some(*ticks),
        _ => None,
    };
    Some(DragonRenderState {
        additive_eyes: version < 4080,
        dissolve_mask: version >= 4786,
        death_ticks,
    })
}

fn historical_magma_cube(entity: &Entity, pose: &mut ResolvedPose) {
    if let Some(size) = integer(entity.data.get("Size")) {
        // Slime reads a Java int and adds one before setSize clamps the result.
        // The catalog binding instead uses a saturating 64-bit offset.
        let narrowed = size as i32;
        if i64::from(narrowed) != size || narrowed == i32::MAX {
            pose.scale = narrowed.wrapping_add(1).clamp(1, 127) as f32;
        }
    }
}

/// Top-level NBT keys this module reads for the given entity.
pub(crate) fn consumed_paths(entity: &Entity, data_version: i32) -> &'static [&'static str] {
    match entity.id.as_str() {
        "minecraft:ender_dragon"
            if dragon_render_state(entity, data_version)
                .is_some_and(|state| state.death_ticks.is_some()) =>
        {
            &["DragonDeathTime"]
        }
        "minecraft:wither" => &["Invul"],
        "minecraft:ravager" => &["AttackTick", "RoarTick", "StunTick"],
        "minecraft:enderman" => &["carriedBlockState"],
        "minecraft:vex" => &["VexFlags"],
        "minecraft:arrow" => match (
            arrow_save_format(data_version),
            arrow_shake_ticks(entity, data_version).is_some(),
        ) {
            (Some(ArrowSaveFormat::NumericEffects), true) => {
                &["Color", "Potion", "CustomPotionEffects", "shake"]
            }
            (Some(ArrowSaveFormat::NumericEffects), false) => {
                &["Color", "Potion", "CustomPotionEffects"]
            }
            (Some(ArrowSaveFormat::NamedEffects), true) => {
                &["Color", "Potion", "custom_potion_effects", "shake"]
            }
            (Some(ArrowSaveFormat::NamedEffects), false) => {
                &["Color", "Potion", "custom_potion_effects"]
            }
            (Some(ArrowSaveFormat::PickupComponents), true) => &["item", "shake"],
            (Some(ArrowSaveFormat::PickupComponents), false) => &["item"],
            (None, _) => &[],
        },
        "minecraft:spectral_arrow" if arrow_shake_ticks(entity, data_version).is_some() => {
            &["shake"]
        }
        _ => &[],
    }
}

#[derive(Clone, Copy)]
enum ArrowSaveFormat {
    NumericEffects,
    NamedEffects,
    PickupComponents,
}

fn arrow_save_format(version: i32) -> Option<ArrowSaveFormat> {
    // Saved state is verified per release, independently of model windows.
    Some(match version {
        3463 | 3465 => ArrowSaveFormat::NumericEffects,
        3578 | 3698 | 3700 => ArrowSaveFormat::NamedEffects,
        3837 | 3839 | 3953 | 3955 | 4080 | 4082 | 4189 | 4325 | 4435 | 4438 | 4440 | 4554
        | 4556 | 4671 | 4786 | 4788 | 4790 | 4903 | 5023 => ArrowSaveFormat::PickupComponents,
        _ => return None,
    })
}

pub(crate) fn arrow_version_is_verified(version: i32) -> bool {
    arrow_save_format(version).is_some()
}

fn arrow_shake_ticks(entity: &Entity, version: i32) -> Option<u8> {
    arrow_save_format(version)?;
    // AbstractArrow reads a numeric byte and masks it with 255. Keep the
    // default for missing tags, but leave present nonnumeric tags unhandled.
    match entity.data.get("shake") {
        None => Some(0),
        Some(NbtValue::Float(value)) => Some(arrow_floor(f64::from(*value), version) as u8),
        Some(NbtValue::Double(value)) => Some(arrow_floor(*value, version) as u8),
        value => integer(value).map(|value| value as u8),
    }
}

fn arrow_floor(value: f64, version: i32) -> i32 {
    // Before 26.1, Mth.floor casts first and subtracts one when the input is
    // smaller, wrapping MIN to MAX. 26.x floors first and then casts.
    if version < 4786 && value < f64::from(i32::MIN) {
        return i32::MAX;
    }
    value.floor() as i32
}

fn arrow_shake(ticks: u8, version: i32) -> f32 {
    // The client samples a 65536-entry sine table. The index calculation
    // switched from float to double in 1.21.11.
    let phase = f32::from(ticks) * 3.0;
    let index = if version < 4671 {
        (phase * 10_430.378) as u32
    } else {
        (f64::from(phase) * (65536.0 / std::f64::consts::TAU)) as u32
    };
    let angle = f64::from(index & 0xffff) * (std::f64::consts::TAU / 65536.0);
    -(angle.sin() as f32) * f32::from(ticks)
}

fn arrow(entity: &Entity, data_version: i32, variant: &mut Arc<EntityVariant>) {
    let tipped = match arrow_save_format(data_version) {
        Some(ArrowSaveFormat::NumericEffects) => legacy_arrow_tipped(entity, false),
        Some(ArrowSaveFormat::NamedEffects) => legacy_arrow_tipped(entity, true),
        Some(ArrowSaveFormat::PickupComponents) => {
            let item = entity.data.get("item");
            item.is_some_and(crate::equipment::nonempty_stack)
                && item
                    .and_then(arrow_compound)
                    .and_then(|item| item.get("components"))
                    .and_then(arrow_compound)
                    .and_then(|components| {
                        components
                            .get("minecraft:potion_contents")
                            .or_else(|| components.get("potion_contents"))
                    })
                    .and_then(arrow_compound)
                    .and_then(|contents| contents.get("custom_color"))
                    .and_then(arrow_color)
                    .is_some_and(|color| color > 0)
        }
        None => false,
    };
    if !tipped {
        return;
    }
    // TippableArrowRenderer tests signed color > 0, not color != -1.
    // Modern derived colors carry opaque alpha and are negative; custom integer
    // colors retain their signed value. The renderer swaps an atlas, never tints.
    let texture = if data_version >= 4786 {
        "entity/projectiles/arrow_tipped"
    } else {
        "entity/projectiles/tipped_arrow"
    };
    match &mut Arc::make_mut(variant).model {
        VariantModel::Parts(parts) => {
            if let Some(slot) = parts.textures.first_mut() {
                *slot = texture.into();
            }
        }
        VariantModel::Billboard(billboard) => billboard.texture = texture.into(),
        _ => {}
    }
}

fn legacy_arrow_tipped(entity: &Entity, named_effects: bool) -> bool {
    if let Some(color) = entity.data.get("Color").and_then(legacy_arrow_color) {
        return color > 0;
    }
    let potion = match entity.data.get("Potion") {
        Some(NbtValue::String(potion)) => potion.strip_prefix("minecraft:").unwrap_or(potion),
        _ => "",
    };
    // These are the nonempty-effect registrations in 1.20–1.20.4.
    if matches!(
        potion,
        "fire_resistance"
            | "harming"
            | "healing"
            | "invisibility"
            | "leaping"
            | "long_fire_resistance"
            | "long_invisibility"
            | "long_leaping"
            | "long_night_vision"
            | "long_poison"
            | "long_regeneration"
            | "long_slow_falling"
            | "long_slowness"
            | "long_strength"
            | "long_swiftness"
            | "long_turtle_master"
            | "long_water_breathing"
            | "long_weakness"
            | "luck"
            | "night_vision"
            | "poison"
            | "regeneration"
            | "slow_falling"
            | "slowness"
            | "strength"
            | "strong_harming"
            | "strong_healing"
            | "strong_leaping"
            | "strong_poison"
            | "strong_regeneration"
            | "strong_slowness"
            | "strong_strength"
            | "strong_swiftness"
            | "strong_turtle_master"
            | "swiftness"
            | "turtle_master"
            | "water_breathing"
            | "weakness"
    ) {
        return true;
    }
    let (effects_key, particles_key) = if named_effects {
        ("custom_potion_effects", "show_particles")
    } else {
        ("CustomPotionEffects", "ShowParticles")
    };
    let mut has_effect = false;
    if let Some(NbtValue::List(effects)) = entity.data.get(effects_key) {
        for effect in &effects.values {
            let Some(effect) = arrow_compound(effect) else {
                continue;
            };
            let registered = if named_effects {
                matches!(effect.get("id"), Some(NbtValue::String(id)) if named_arrow_effect(id))
            } else {
                effect
                    .get("Id")
                    .and_then(legacy_arrow_color)
                    .is_some_and(|id| (1..=33).contains(&id))
            };
            if !registered {
                continue;
            }
            has_effect = true;
            // MobEffectInstance only overrides the visible default for Byte tags.
            if !matches!(effect.get(particles_key), Some(NbtValue::Byte(0))) {
                return true;
            }
        }
    }
    // PotionUtils gives an empty effect list a positive default, but a nonempty
    // list with no visible effects yields zero. EMPTY itself remains color -1.
    !has_effect && matches!(potion, "water" | "mundane" | "thick" | "awkward")
}

fn named_arrow_effect(id: &str) -> bool {
    matches!(
        id.strip_prefix("minecraft:").unwrap_or(id),
        "absorption"
            | "bad_omen"
            | "blindness"
            | "conduit_power"
            | "darkness"
            | "dolphins_grace"
            | "fire_resistance"
            | "glowing"
            | "haste"
            | "health_boost"
            | "hero_of_the_village"
            | "hunger"
            | "instant_damage"
            | "instant_health"
            | "invisibility"
            | "jump_boost"
            | "levitation"
            | "luck"
            | "mining_fatigue"
            | "nausea"
            | "night_vision"
            | "poison"
            | "regeneration"
            | "resistance"
            | "saturation"
            | "slow_falling"
            | "slowness"
            | "speed"
            | "strength"
            | "unluck"
            | "water_breathing"
            | "weakness"
            | "wither"
    )
}

fn legacy_arrow_color(value: &NbtValue) -> Option<i32> {
    match value {
        NbtValue::Float(value) => Some(arrow_floor(f64::from(*value), 3465)),
        NbtValue::Double(value) => Some(arrow_floor(*value, 3465)),
        _ => arrow_color(value),
    }
}

fn arrow_compound(value: &NbtValue) -> Option<&blockscope_nbt::NbtCompound> {
    match value {
        NbtValue::Compound(compound) => Some(compound),
        _ => None,
    }
}

fn arrow_color(value: &NbtValue) -> Option<i32> {
    Some(match value {
        NbtValue::Byte(value) => i32::from(*value),
        NbtValue::Short(value) => i32::from(*value),
        NbtValue::Int(value) => *value,
        NbtValue::Long(value) => *value as i32,
        NbtValue::Float(value) => *value as i32,
        NbtValue::Double(value) => *value as i32,
        _ => return None,
    })
}

// Local 1.20.1 and 26.2 setupAnim/translateToHand bytecode agree at the
// static tick-zero frame. Holding/dancing interpolation is not saved NBT;
// never infer a completed holding animation merely from a nonempty stack.
fn allay(pose: &mut ResolvedPose) {
    pose.part_translations
        .insert("root".into(), [0.0, -0.25, 0.0]);
    pose.part_rotations.insert("body".into(), [0.0; 3]);
    for (side, sign) in [("right", 1.0), ("left", -1.0)] {
        pose.part_rotations.insert(
            format!("{side}_arm"),
            [0.0, 0.0, -sign * 0.436_332_32_f32.to_degrees()],
        );
        pose.part_rotations
            .insert(format!("{side}_wing"), [-25.0, -sign * 18.0, 0.0]);
    }
}

fn vex(entity: &Entity, variant: &mut Arc<EntityVariant>, pose: &mut ResolvedPose) {
    // Charging is an explicit renderer flag, not reconstructed from targets or motion.
    let charging = integer(entity.data.get("VexFlags")).is_some_and(|flags| flags & 1 != 0);
    if charging
        && let VariantModel::Parts(parts) = &mut Arc::make_mut(variant).model
        && let Some(texture) = parts.textures.first_mut()
    {
        *texture = "entity/illager/vex_charging".into();
    }
    let paths = if entity.data.get("equipment").is_some() {
        ["equipment.mainhand", "equipment.offhand"]
    } else {
        ["HandItems[0]", "HandItems[1]"]
    };
    let left_handed = matches!(entity.data.get("LeftHanded"), Some(NbtValue::Byte(value)) if *value != 0)
        || matches!(entity.data.get("main_hand"), Some(NbtValue::String(hand)) if hand == "left");
    let mut held = paths.map(|path| {
        crate::NbtPath::parse(path)
            .expect("fixed hand path")
            .get(&entity.data)
            .is_some_and(crate::equipment::nonempty_stack)
    });
    if left_handed {
        held.swap(0, 1);
    }
    let unarmed = !held.contains(&true);
    pose.part_rotations
        .insert("body".into(), [if charging { 0.0 } else { -9.0 }, 0.0, 0.0]);
    for (index, (side, sign)) in [("right", 1.0), ("left", -1.0)].into_iter().enumerate() {
        let rotation = if charging && (held[index] || unarmed) {
            [
                (if held[index] {
                    -3.665_191_4_f32
                } else {
                    1.221_730_5_f32
                })
                .to_degrees(),
                sign * 0.261_799_4_f32.to_degrees(),
                sign * (0.471_238_88_f32 + 0.1).to_degrees(),
            ]
        } else {
            [0.0, 0.0, -sign * (0.628_318_55_f32 + 0.1).to_degrees()]
        };
        pose.part_rotations.insert(format!("{side}_arm"), rotation);
        pose.part_rotations
            .insert(format!("{side}_wing"), [-27.0, sign * -79.2, sign * -27.0]);
    }
}

fn snow_golem(entity: &Entity, variant: &mut Arc<EntityVariant>) {
    if !matches!(entity.data.get("Invisible"), Some(NbtValue::Byte(value)) if *value != 0) {
        return;
    }
    let VariantModel::Parts(parts) = &mut Arc::make_mut(variant).model else {
        return;
    };
    // SnowGolemHeadLayer omits the opaque pumpkin for invisible golems.
    // The outline-only branch requires viewer context, reported by meshing.
    let pumpkin = crate::NbtPath::parse("Pumpkin").expect("fixed pumpkin source");
    parts.attachments.retain(|attachment| {
        attachment.kind != crate::AttachmentKind::Block || attachment.source != pumpkin
    });
}

fn enderman(entity: &Entity, variant: &mut Arc<EntityVariant>, pose: &mut ResolvedPose) {
    let Some(value) = entity.data.get("carriedBlockState") else {
        return;
    };
    let name = match value {
        NbtValue::Compound(state) => state.get("Name").and_then(|value| match value {
            NbtValue::String(name) => Some(name.as_str()),
            _ => None,
        }),
        NbtValue::String(name) => Some(name.as_str()),
        _ => None,
    };
    if matches!(
        name,
        Some(
            "air"
                | "minecraft:air"
                | "cave_air"
                | "minecraft:cave_air"
                | "void_air"
                | "minecraft:void_air"
        )
    ) {
        return;
    }
    let VariantModel::Parts(parts) = &mut Arc::make_mut(variant).model else {
        return;
    };
    // CarriedBlockLayer has the same matrix in the supplied 1.20.1, 1.21.11
    // and 26.2 jars. This is its collapsed Y-up transform with model origin24.
    parts.attachments.push(crate::Attachment {
        part: None,
        kind: crate::AttachmentKind::Block,
        source: crate::NbtPath::parse("carriedBlockState").expect("fixed carried-block path"),
        when: None,
        transform: crate::TransformSpec {
            translation: [0.0, 10.180_922, -10.973_94],
            rotation: [-27.236_313, -41.641_144, 18.881_721],
            scale: [-0.5, 0.5, 0.5],
        },
        default_state: None,
        fixed_state: None,
        display_offset: None,
        centered: true,
        item_context: crate::AttachmentItemContext::Fixed,
    });
    if name.is_some() {
        let x = 0.5f32.to_degrees();
        let z = 0.05f32.to_degrees();
        pose.part_rotations.insert("right_arm".into(), [x, 0.0, -z]);
        pose.part_rotations.insert("left_arm".into(), [x, 0.0, z]);
    }
}

/// `WitherBossRenderer`: the saved `Invul` counter shrinks the boss and swaps
/// the body texture while the spawn invulnerability window is running.
fn wither(entity: &Entity, variant: &mut Arc<EntityVariant>, pose: &mut ResolvedPose) {
    // `extractRenderState` subtracts the frame delta from a positive counter and
    // clamps everything else to zero, so a static frame sees the saved value.
    let Some(ticks) = integer(entity.data.get("Invul")).filter(|ticks| *ticks > 0) else {
        return;
    };
    let ticks = ticks as f32;

    // `WitherBossRenderer.scale` replaces the renderer scale with 2 - t/220 * 0.5
    // instead of multiplying `RenderState.scale`, so apply it as a ratio.
    pose.scale *= (2.0 - ticks / 220.0 * 0.5) / 2.0;

    // `getTextureLocation` floors the counter: the normal texture returns for a
    // non-positive counter and for the odd 5-tick bands inside 1..=80.
    let floored = ticks.floor() as i64;
    let normal = floored <= 80 && floored / 5 % 2 == 1;
    if normal {
        return;
    }
    let VariantModel::Parts(parts) = &mut Arc::make_mut(variant).model else {
        return;
    };
    if let Some(slot) = parts.textures.first_mut() {
        *slot = "entity/wither/wither_invulnerable".to_string();
    }
}

/// `RavagerModel.setupAnim` driven by the three saved animation counters.
///
/// The neck and mouth pivots are absolute in vanilla, so only the delta from the
/// baked `PartPose` is written here; the model keeps its audited rest geometry.
fn ravager(entity: &Entity, pose: &mut ResolvedPose) {
    let attack = positive_ticks(entity, "AttackTick");
    let stunned = positive_ticks(entity, "StunTick");
    let roar = positive_ticks(entity, "RoarTick");

    // Neck offsets are deltas from the baked (0, -7, 5.5) PartPose in Y-down
    // model units; flipping Y keeps X and Z and negates the vertical delta.
    let mut neck_offset = [0.0f32; 3];
    let neck_x: f32;
    let mouth_x: f32;
    if attack > 0.0 {
        let wave = triangle_wave(attack, 10.0);
        let eased = (1.0 + wave) * 0.5;
        let lift = eased.powi(3) * 12.0;
        // The baked neck has no X rotation, so its sine term vanishes.
        neck_offset[2] = lift - 12.0;
        neck_x = 0.0;
        mouth_x = if attack > 5.0 {
            ((attack - 4.0) / 4.0).sin() * std::f32::consts::PI * 0.4
        } else {
            0.157_079_64 * (std::f32::consts::PI * attack / 10.0).sin()
        };
    } else {
        let is_stunned = stunned > 0.0;
        neck_x = if is_stunned { 0.219_911_49 } else { 0.0 };
        mouth_x = if is_stunned {
            std::f32::consts::PI * 0.05
        } else if roar > 0.0 {
            let animation = (20.0 - roar) / 20.0;
            std::f32::consts::FRAC_PI_2 * (animation * std::f32::consts::PI * 0.25).sin()
        } else {
            std::f32::consts::PI * 0.01
        };
        if is_stunned {
            neck_offset[0] = (f64::from(stunned) / 40.0 * 10.0).sin() as f32 * 3.0;
        }
    }

    let neck_rotation = [-neck_x.to_degrees(), 0.0, 0.0];
    pose.part_translations.insert("neck".into(), neck_offset);
    pose.part_rotations.insert("neck".into(), neck_rotation);
    pose.part_rotations
        .insert("mouth".into(), [-mouth_x.to_degrees(), 0.0, 0.0]);
}

/// `extractRenderState` turns a non-positive saved counter into zero.
fn positive_ticks(entity: &Entity, key: &str) -> f32 {
    integer(entity.data.get(key))
        .filter(|ticks| *ticks > 0)
        .map_or(0.0, |ticks| ticks as f32)
}

/// `Mth.triangleWave(value, period)`.
fn triangle_wave(value: f32, period: f32) -> f32 {
    ((value % period - period * 0.5).abs() - period * 0.25) / (period * 0.25)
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
