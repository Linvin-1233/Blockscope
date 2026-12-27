use crate::entity_type::{EntityDimensions, EntityType, EntityVariant};
use crate::model::ModelFamily;
use crate::pose::{PoseRules, ResolvedPose};
use crate::state::EntityState;
use blockscope_nbt::NbtValue;
use blockscope_scene::Entity;
use std::collections::BTreeSet;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq)]
pub enum ResolvedModel {
    Parts { family: Arc<ModelFamily> },
    Block,
    Item,
    Painting,
    Billboard,
    Display,
    Special,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedEntity {
    pub entity_type: Arc<EntityType>,
    pub variant: Arc<EntityVariant>,
    pub model: ResolvedModel,
    pub pose: ResolvedPose,
    pub state: EntityState,
    pub dimensions: EntityDimensions,
    pub known: bool,
    pub version_fallback: bool,
    pub variant_fallback: bool,
    /// Why an explicitly requested profile could not be resolved entirely offline.
    pub profile_fallback: Option<&'static str>,
    /// Top-level NBT keys read by code paths outside the catalog data.
    /// The fixture audit uses this to separate consumed keys from real gaps.
    pub code_paths: BTreeSet<&'static str>,
}

pub(crate) fn resolve_pose(entity: &Entity, rules: &PoseRules, default_scale: f32) -> ResolvedPose {
    let mut yaw = entity.rotation[0];
    let mut pitch = entity.rotation[1];

    if let Some(path) = &rules.yaw_source
        && let Some(value) = path.get(&entity.data).and_then(read_f32)
    {
        yaw = value;
    }
    if let Some(path) = &rules.pitch_source
        && let Some(value) = path.get(&entity.data).and_then(read_f32)
    {
        pitch = value;
    }

    let mut part_rotations = rules.fixed_rotations.clone();
    for binding in &rules.part_bindings {
        let rotation = binding
            .source
            .get(&entity.data)
            .and_then(read_f32_vec3)
            .unwrap_or(binding.default);
        part_rotations.insert(binding.part.clone(), rotation);
    }

    let mut hidden_parts = rules.hidden_parts.clone();
    for binding in &rules.visibility_bindings {
        let visible = match binding.source.get(&entity.data) {
            Some(value) => binding.equals.matches(value),
            None => binding.missing_visible,
        };
        if !visible {
            hidden_parts.insert(binding.part.clone());
        }
    }

    let mut scale = default_scale;
    for binding in &rules.scale_bindings {
        if binding
            .source
            .get(&entity.data)
            .is_some_and(|value| binding.equals.matches(value))
        {
            scale *= binding.scale;
        }
    }
    for binding in &rules.numeric_scale_bindings {
        let value = binding
            .source
            .get(&entity.data)
            .and_then(read_i64)
            .unwrap_or(binding.default)
            .saturating_add(binding.offset)
            .clamp(binding.clamp[0], binding.clamp[1]);
        scale *= value as f32 * binding.multiplier + binding.addend;
    }

    ResolvedPose {
        yaw,
        pitch,
        head_part: rules.head_part.clone(),
        part_rotations,
        part_translations: Default::default(),
        hidden_parts,
        body_hidden: false,
        scale,
    }
}

fn read_i64(value: &NbtValue) -> Option<i64> {
    match value {
        NbtValue::Byte(value) => Some(i64::from(*value)),
        NbtValue::Short(value) => Some(i64::from(*value)),
        NbtValue::Int(value) => Some(i64::from(*value)),
        NbtValue::Long(value) => Some(*value),
        _ => None,
    }
}

fn read_f32(value: &NbtValue) -> Option<f32> {
    let value = match value {
        NbtValue::Byte(value) => f32::from(*value),
        NbtValue::Short(value) => f32::from(*value),
        NbtValue::Int(value) => *value as f32,
        NbtValue::Long(value) => *value as f32,
        NbtValue::Float(value) => *value,
        NbtValue::Double(value) => *value as f32,
        _ => return None,
    };
    value.is_finite().then_some(value)
}

fn read_f32_vec3(value: &NbtValue) -> Option<[f32; 3]> {
    let NbtValue::List(list) = value else {
        return None;
    };
    if list.values.len() != 3 {
        return None;
    }
    Some([
        read_f32(&list.values[0])?,
        read_f32(&list.values[1])?,
        read_f32(&list.values[2])?,
    ])
}
