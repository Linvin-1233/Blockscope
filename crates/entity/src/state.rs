use crate::entity_type::EntityDimensions;
use crate::{NbtPath, ResolvedPose};
use blockscope_nbt::NbtValue;
use blockscope_scene::{BlockStateKey, Entity};

/// Semantic state that is not represented by catalog variants.
///
/// Variants cover model and texture choices. This enum covers values that
/// change renderer behavior inside one model, such as a sprite index or a
/// saved interaction hitbox.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum EntityState {
    #[default]
    Default,
    ExperienceOrb(ExperienceOrbState),
    FurnaceMinecart(FurnaceMinecartState),
    Interaction(InteractionState),
    Shulker(ShulkerState),
    AreaEffectCloud(AreaEffectCloudState),
    EvokerFangs(EvokerFangsState),
    FireworkRocket(FireworkRocketState),
    Item(ItemState),
    Pillager(PillagerState),
}

#[derive(Debug, Clone, PartialEq)]
pub struct PillagerState {
    pub holding_crossbow: bool,
}

impl PillagerState {
    pub(crate) fn apply_pose(&self, pose: &mut ResolvedPose) {
        // Pillager.getArmPose never returns CROSSED, including when empty-handed.
        pose.hidden_parts.insert("arms".into());
        for name in ["right_arm", "left_arm"] {
            pose.hidden_parts.remove(name);
        }
        if self.holding_crossbow {
            // IllagerModel uses right-handed animateCrossbowHold for either held hand.
            for (name, x, y) in [
                ("right_arm", -std::f32::consts::FRAC_PI_2 + 0.1, -0.3f32),
                ("left_arm", -1.5, 0.6f32),
            ] {
                pose.part_rotations.insert(
                    name.into(),
                    [-x.to_degrees() - pose.pitch, y.to_degrees(), 0.0],
                );
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AreaEffectCloudState {
    pub color: i64,
    pub duration: i64,
    pub particle: String,
    pub radius: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EvokerFangsState {
    pub warmup: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FireworkRocketState {
    pub shot_at_angle: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ItemState {
    pub age: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShulkerAttachFace {
    Down,
    Up,
    North,
    South,
    West,
    East,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ShulkerState {
    pub attach_face: ShulkerAttachFace,
    /// Normalized 0..1 peek amount derived from the saved byte (0..100).
    pub peek: f32,
}

impl ShulkerState {
    /// Vanilla sets the lid pivot to `16 + sin((0.5 + peek) * PI) * 8` in
    /// Y-down model units. Converted to Y-up this is a lift from the rest pivot.
    pub fn lid_translation(&self) -> f32 {
        let phase = (0.5 + self.peek) * std::f32::consts::PI;
        8.0 - 8.0 * phase.sin()
    }

    /// `ShulkerModel.setupAnim` twists the open lid by up to PI/8 radians.
    pub fn lid_yaw(&self) -> f32 {
        if self.peek <= 0.3 {
            return 0.0;
        }
        let amount = -1.0 + ((0.5 + self.peek) * std::f32::consts::PI).sin();
        amount.powi(4) * 22.5
    }

    /// Y-up quaternion converted from `attachFace.getOpposite().getRotation()`.
    /// The local +Y axis maps to the direction the shulker opens toward.
    pub fn orientation_quaternion(&self) -> [f64; 4] {
        match self.attach_face {
            ShulkerAttachFace::Down => [0.0, 0.0, 0.0, 1.0],
            ShulkerAttachFace::Up => [1.0, 0.0, 0.0, 0.0],
            ShulkerAttachFace::North => {
                let value = std::f64::consts::FRAC_1_SQRT_2;
                [0.0, value, value, 0.0]
            }
            ShulkerAttachFace::South => {
                let value = std::f64::consts::FRAC_1_SQRT_2;
                [-value, 0.0, 0.0, value]
            }
            ShulkerAttachFace::West => [-0.5, -0.5, -0.5, 0.5],
            ShulkerAttachFace::East => [-0.5, 0.5, 0.5, 0.5],
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExperienceOrbState {
    pub value: i64,
    pub age: i64,
}

impl ExperienceOrbState {
    /// Vanilla maps orb values onto an 11-sprite atlas, using 16x16 cells in a
    /// 64x64 texture.
    pub fn icon(&self) -> u32 {
        for (threshold, icon) in [
            (2477, 10),
            (1237, 9),
            (617, 8),
            (307, 7),
            (149, 6),
            (73, 5),
            (37, 4),
            (17, 3),
            (7, 2),
            (3, 1),
        ] {
            if self.value >= threshold {
                return icon;
            }
        }
        0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FurnaceMinecartState {
    pub fuel: i64,
}

impl FurnaceMinecartState {
    pub const fn lit(&self) -> bool {
        self.fuel > 0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct InteractionState {
    pub width: f32,
    pub height: f32,
    pub response: bool,
}

impl EntityState {
    /// NBT keys interpreted by this state slice. The fixture audit uses this
    /// list to separate known semantic fields from unhandled model state.
    pub fn nbt_paths(&self) -> &'static [&'static str] {
        match self {
            Self::Default => &[],
            Self::ExperienceOrb(_) => &["Value", "Age"],
            Self::FurnaceMinecart(_) => &["Fuel"],
            Self::Interaction(_) => &["width", "height", "response"],
            Self::Shulker(_) => &["AttachFace", "Peek"],
            Self::AreaEffectCloud(_) => &["Color", "Duration", "Particle", "Radius"],
            Self::EvokerFangs(_) => &["Warmup"],
            Self::FireworkRocket(_) => &["ShotAtAngle"],
            Self::Item(_) => &["Age"],
            Self::Pillager(_) => &["HandItems", "equipment"],
        }
    }

    /// Apply state that changes the display block inside an attachment.
    pub fn apply_block_state(&self, block: &mut BlockStateKey) {
        if let Self::FurnaceMinecart(state) = self
            && block.name == "minecraft:furnace"
        {
            block.properties.insert(
                "lit".to_string(),
                if state.lit() { "true" } else { "false" }.to_string(),
            );
        }
    }

    pub fn dimensions(&self) -> Option<EntityDimensions> {
        match self {
            Self::Interaction(state) => Some(EntityDimensions {
                width: state.width,
                height: state.height,
            }),
            _ => None,
        }
    }
}

pub(crate) fn resolve_state(entity: &Entity, _data_version: i32) -> EntityState {
    match entity.id.as_str() {
        "minecraft:experience_orb" => EntityState::ExperienceOrb(ExperienceOrbState {
            value: integer(entity.data.get("Value")).unwrap_or(0),
            age: integer(entity.data.get("Age")).unwrap_or(0),
        }),
        "minecraft:furnace_minecart" => EntityState::FurnaceMinecart(FurnaceMinecartState {
            fuel: integer(entity.data.get("Fuel")).unwrap_or(0),
        }),
        "minecraft:interaction" => EntityState::Interaction(InteractionState {
            width: finite_f32(entity.data.get("width")).unwrap_or(1.0),
            height: finite_f32(entity.data.get("height")).unwrap_or(1.0),
            response: boolean(entity.data.get("response")).unwrap_or(false),
        }),
        "minecraft:shulker" => EntityState::Shulker(ShulkerState {
            attach_face: integer(entity.data.get("AttachFace"))
                .map(attach_face)
                .unwrap_or(ShulkerAttachFace::Down),
            peek: (integer(entity.data.get("Peek")).unwrap_or(0) as f32 * 0.01).clamp(0.0, 1.0),
        }),
        "minecraft:area_effect_cloud" => EntityState::AreaEffectCloud(AreaEffectCloudState {
            color: integer(entity.data.get("Color")).unwrap_or(0),
            duration: integer(entity.data.get("Duration")).unwrap_or(600),
            particle: string(entity.data.get("Particle"))
                .unwrap_or("minecraft:entity_effect")
                .to_string(),
            radius: finite_f32(entity.data.get("Radius")).unwrap_or(3.0),
        }),
        "minecraft:evoker_fangs" => EntityState::EvokerFangs(EvokerFangsState {
            warmup: integer(entity.data.get("Warmup")).unwrap_or(0),
        }),
        "minecraft:firework_rocket" => EntityState::FireworkRocket(FireworkRocketState {
            shot_at_angle: boolean(entity.data.get("ShotAtAngle")).unwrap_or(false),
        }),
        "minecraft:item" => EntityState::Item(ItemState {
            age: integer(entity.data.get("Age")).unwrap_or(0),
        }),
        "minecraft:pillager" => EntityState::Pillager(PillagerState {
            holding_crossbow: if entity.data.get("equipment").is_some() {
                ["equipment.mainhand", "equipment.offhand"]
            } else {
                ["HandItems[0]", "HandItems[1]"]
            }
            .iter()
            .any(|path| {
                let path = NbtPath::parse(path).expect("fixed equipment path");
                let Some(NbtValue::Compound(stack)) = path.get(&entity.data) else {
                    return false;
                };
                string(stack.get("id")) == Some("minecraft:crossbow")
                    && integer(stack.get("count").or_else(|| stack.get("Count")))
                        .is_none_or(|count| count > 0)
            }),
        }),
        _ => EntityState::Default,
    }
}

fn attach_face(value: i64) -> ShulkerAttachFace {
    match value {
        1 => ShulkerAttachFace::Up,
        2 => ShulkerAttachFace::North,
        3 => ShulkerAttachFace::South,
        4 => ShulkerAttachFace::West,
        5 => ShulkerAttachFace::East,
        _ => ShulkerAttachFace::Down,
    }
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

fn finite_f32(value: Option<&NbtValue>) -> Option<f32> {
    let value = match value? {
        NbtValue::Byte(value) => f32::from(*value),
        NbtValue::Short(value) => f32::from(*value),
        NbtValue::Int(value) => *value as f32,
        NbtValue::Long(value) => *value as f32,
        NbtValue::Float(value) => *value,
        NbtValue::Double(value) => *value as f32,
        _ => return None,
    };
    (value.is_finite() && value >= 0.0).then_some(value)
}

fn string(value: Option<&NbtValue>) -> Option<&str> {
    match value? {
        NbtValue::String(value) => Some(value),
        _ => None,
    }
}

fn boolean(value: Option<&NbtValue>) -> Option<bool> {
    match value? {
        NbtValue::Byte(value) => Some(*value != 0),
        NbtValue::Short(value) => Some(*value != 0),
        NbtValue::Int(value) => Some(*value != 0),
        NbtValue::Long(value) => Some(*value != 0),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{EntityState, ExperienceOrbState};

    #[test]
    fn orb_icons_follow_the_vanilla_thresholds() {
        let state = |value| ExperienceOrbState { value, age: 0 }.icon();
        assert_eq!(state(2), 0);
        assert_eq!(state(3), 1);
        assert_eq!(state(2477), 10);
    }

    #[test]
    fn default_state_has_no_nbt_paths() {
        assert!(EntityState::Default.nbt_paths().is_empty());
    }
}
