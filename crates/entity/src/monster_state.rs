use crate::{EntityVariant, ModelFamily, ResolvedPose, VariantModel};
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
    _data_version: i32,
    _family: &mut Arc<ModelFamily>,
    variant: &mut Arc<EntityVariant>,
    pose: &mut ResolvedPose,
) {
    match entity.id.as_str() {
        "minecraft:wither" => wither(entity, variant, pose),
        "minecraft:ravager" => ravager(entity, pose),
        _ => {}
    }
}

/// Top-level NBT keys this module reads for the given entity.
pub(crate) fn consumed_paths(entity: &Entity) -> &'static [&'static str] {
    match entity.id.as_str() {
        "minecraft:wither" => &["Invul"],
        "minecraft:ravager" => &["AttackTick", "RoarTick", "StunTick"],
        _ => &[],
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
