use crate::container::{RawRegion, number_to_i64};
use crate::error::{LitematicError, LitematicErrorCode};
use blockscope_nbt::{NbtCompound, NbtList, NbtValue};
use blockscope_scene::{
    BlockEntity, BlockStateKey, Diagnostic, DiagnosticCode, DiagnosticSeverity, Entity,
    PackedIndices,
};
use std::collections::BTreeMap;
mod instances;

/// A region with a canonical palette, validated indices, and auxiliary data.
#[derive(Debug, Clone, PartialEq)]
pub struct RegionData {
    pub palette: Vec<BlockStateKey>,
    pub states: PackedIndices,
    pub block_entities: Vec<BlockEntity>,
    pub entities: Vec<Entity>,
    pub instances: Vec<blockscope_nbt::EntityInstance>,
    pub pending_block_tick_count: usize,
    pub pending_fluid_tick_count: usize,
    pub diagnostics: Vec<Diagnostic>,
}

impl RawRegion {
    /// Consume this region and decode its palette, states, and block entities.
    pub fn into_data(self) -> Result<RegionData, LitematicError> {
        let RawRegion {
            name,
            format_version,
            size,
            size_abs,
            max_coordinate,
            volume,
            palette,
            mut block_states,
            block_state_repetitions,
            block_entities,
            entities,
            mut instances,
            pending_block_ticks,
            pending_fluid_ticks,
            ..
        } = self;

        let palette = parse_palette(&palette, &name)?;
        let bits = PackedIndices::bits_for_palette(palette.len());
        let expected = PackedIndices::expected_long_count(volume, bits).ok_or_else(|| {
            LitematicError::new(
                LitematicErrorCode::ResourceLimit,
                format!("region '{name}' packed state size overflow"),
            )
        })?;

        let actual = block_states
            .len()
            .checked_mul(block_state_repetitions)
            .ok_or_else(|| {
                LitematicError::new(
                    LitematicErrorCode::BlockStateDataLengthMismatch,
                    format!("region '{name}' block state array length does not fit in u64"),
                )
            })? as u64;

        if actual < expected || (block_state_repetitions != 1 && actual != expected) {
            return Err(LitematicError::new(
                LitematicErrorCode::BlockStateDataLengthMismatch,
                format!(
                    "region '{name}' BlockStates has {actual} longs, expected {expected} for volume {volume} and {bits} bits"
                ),
            ));
        }

        // SlopeCraft 5.x writes `volume * bits` longs instead of the packed
        // word count and leaves the tail zeroed. Litematica ignores the extra
        // words, so accept them as padding but keep rejecting meaningful data.
        let mut padding_longs = 0usize;
        if actual > expected {
            let expected_len = usize::try_from(expected).map_err(|_| {
                LitematicError::new(
                    LitematicErrorCode::ResourceLimit,
                    format!("region '{name}' expected block state length does not fit in usize"),
                )
            })?;
            if block_states[expected_len..].iter().any(|value| *value != 0) {
                return Err(LitematicError::new(
                    LitematicErrorCode::BlockStateDataLengthMismatch,
                    format!(
                        "region '{name}' BlockStates has {actual} longs, expected {expected} for volume {volume} and {bits} bits; trailing data is not zero padding"
                    ),
                ));
            }
            padding_longs = block_states.len() - expected_len;
            block_states.truncate(expected_len);
            block_states.shrink_to_fit();
        }

        let states =
            PackedIndices::from_pattern(bits, block_states, volume, block_state_repetitions)
                .ok_or_else(|| {
                    LitematicError::new(
                        LitematicErrorCode::BlockStateDataLengthMismatch,
                        format!("region '{name}' packed state array is inconsistent"),
                    )
                })?;

        validate_indices(&states, palette.len(), size_abs, &name)?;

        let mut diagnostics = Vec::new();
        if padding_longs > 0 {
            diagnostics.push(
                Diagnostic::new(
                    DiagnosticCode::BlockStatePaddingIgnored,
                    DiagnosticSeverity::Warning,
                    format!(
                        "region '{name}' BlockStates has {padding_longs} trailing zero longs beyond the expected {expected}; ignored"
                    ),
                )
                .with_region(&name),
            );
        }
        if palette.iter().all(BlockStateKey::is_air) {
            diagnostics.push(
                Diagnostic::new(
                    DiagnosticCode::EmptyRegion,
                    DiagnosticSeverity::Info,
                    "region palette contains only air",
                )
                .with_region(&name),
            );
        }
        let block_entities = parse_block_entities(
            format_version,
            block_entities,
            size_abs,
            &name,
            &mut diagnostics,
        )?;

        let entities = if instances.is_empty() {
            parse_entities(
                format_version,
                entities,
                size,
                size_abs,
                max_coordinate,
                &name,
                &mut diagnostics,
            )
        } else {
            instances::parse(
                format_version,
                entities,
                &mut instances,
                size,
                size_abs,
                max_coordinate,
                &name,
                &mut diagnostics,
            )
        };
        let pending_block_tick_count = pending_block_ticks.values.len();
        let pending_fluid_tick_count = pending_fluid_ticks.values.len();

        if pending_block_tick_count > 0 || pending_fluid_tick_count > 0 {
            diagnostics.push(
                Diagnostic::new(
                    DiagnosticCode::PendingTicksIgnored,
                    DiagnosticSeverity::Info,
                    format!(
                        "{} block ticks and {} fluid ticks are counted but not executed",
                        pending_block_tick_count, pending_fluid_tick_count
                    ),
                )
                .with_region(&name),
            );
        }

        Ok(RegionData {
            palette,
            states,
            block_entities,
            entities,
            instances,
            pending_block_tick_count,
            pending_fluid_tick_count,
            diagnostics,
        })
    }
}

fn parse_palette(
    palette: &NbtList,
    region_name: &str,
) -> Result<Vec<BlockStateKey>, LitematicError> {
    let mut result = Vec::with_capacity(palette.values.len());

    for (index, value) in palette.values.iter().enumerate() {
        let compound = match value {
            NbtValue::Compound(compound) => compound,
            other => {
                return Err(LitematicError::new(
                    LitematicErrorCode::InvalidPalette,
                    format!(
                        "region '{region_name}' palette entry {index} must be a compound, got {}",
                        other.tag_type().as_str()
                    ),
                ));
            }
        };

        let name = match compound.get("Name") {
            Some(NbtValue::String(name)) => normalize_name(name, region_name, index)?,
            Some(other) => {
                return Err(LitematicError::new(
                    LitematicErrorCode::UnsupportedPaletteFormat,
                    format!(
                        "region '{region_name}' palette entry {index} Name must be a string, got {}",
                        other.tag_type().as_str()
                    ),
                ));
            }
            None => {
                return Err(LitematicError::new(
                    LitematicErrorCode::UnsupportedPaletteFormat,
                    format!("region '{region_name}' palette entry {index} is missing Name"),
                ));
            }
        };

        let properties = match compound.get("Properties") {
            None => BTreeMap::new(),
            Some(NbtValue::Compound(properties)) => {
                parse_properties(properties, region_name, index)?
            }
            Some(other) => {
                return Err(LitematicError::new(
                    LitematicErrorCode::InvalidPalette,
                    format!(
                        "region '{region_name}' palette entry {index} Properties must be a compound, got {}",
                        other.tag_type().as_str()
                    ),
                ));
            }
        };

        result.push(BlockStateKey::new(name, properties));
    }

    Ok(result)
}

fn parse_properties(
    properties: &NbtCompound,
    region_name: &str,
    entry_index: usize,
) -> Result<BTreeMap<String, String>, LitematicError> {
    let mut result = BTreeMap::new();

    for (key, value) in &properties.entries {
        let value = match value {
            NbtValue::String(value) => value.clone(),
            other => {
                return Err(LitematicError::new(
                    LitematicErrorCode::InvalidPalette,
                    format!(
                        "region '{region_name}' palette entry {entry_index} property '{key}' must be a string, got {}",
                        other.tag_type().as_str()
                    ),
                ));
            }
        };
        result.insert(key.clone(), value);
    }

    Ok(result)
}

fn normalize_name(
    name: &str,
    region_name: &str,
    entry_index: usize,
) -> Result<String, LitematicError> {
    if name.is_empty() || name.chars().any(char::is_whitespace) {
        return Err(LitematicError::new(
            LitematicErrorCode::UnsupportedPaletteFormat,
            format!("region '{region_name}' palette entry {entry_index} has an invalid block name"),
        ));
    }

    let mut parts = name.split(':');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(namespace), Some(path), None) if !namespace.is_empty() && !path.is_empty() => {
            Ok(name.to_string())
        }
        (Some(path), None, None) if !path.is_empty() => Ok(format!("minecraft:{path}")),
        _ => Err(LitematicError::new(
            LitematicErrorCode::UnsupportedPaletteFormat,
            format!(
                "region '{region_name}' palette entry {entry_index} has an invalid resource location '{name}'"
            ),
        )),
    }
}

fn normalize_resource_location(name: &str) -> Option<String> {
    if name.is_empty() || name.chars().any(char::is_whitespace) {
        return None;
    }

    let mut parts = name.split(':');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(namespace), Some(path), None) if !namespace.is_empty() && !path.is_empty() => {
            Some(name.to_string())
        }
        (Some(path), None, None) if !path.is_empty() => Some(format!("minecraft:{path}")),
        _ => None,
    }
}

fn validate_indices(
    states: &PackedIndices,
    palette_len: usize,
    size_abs: [u32; 3],
    region_name: &str,
) -> Result<(), LitematicError> {
    let size_x = u64::from(size_abs[0]);
    let size_z = u64::from(size_abs[2]);
    let layer = size_x
        .checked_mul(size_z)
        .ok_or_else(|| invalid_index(region_name, "region layer size overflow"))?;
    let palette_len = u64::try_from(palette_len)
        .map_err(|_| invalid_index(region_name, "palette length does not fit in u64"))?;

    if palette_len >= 1u64 << states.bits() {
        return Ok(());
    }
    let invalid = |index: &u64| u64::from(states.get(*index)) >= palette_len;
    let workers = PackedIndices::scan_workers(states.word_pattern().0.len());
    let first = if states.bits() == 2 {
        // Check all 32 lanes at once. Decode the suspect word normally to
        // ignore final padding and preserve the exact first error position.
        const LOW: u64 = 0x5555_5555_5555_5555;
        states
            .word_pattern()
            .0
            .iter()
            .position(|&word| {
                let word = word as u64;
                match palette_len {
                    1 => word != 0,
                    2 => word & !LOW != 0,
                    3 => word & (word >> 1) & LOW != 0,
                    _ => true,
                }
            })
            .and_then(|word| {
                let start = word as u64 * 32;
                (start..states.volume()).find(invalid)
            })
    } else if workers > 1 {
        let chunk = states.volume().div_ceil(workers as u64);
        std::thread::scope(|scope| {
            let mut tasks = Vec::new();
            for i in 0..workers as u64 {
                let range = i * chunk..((i + 1) * chunk).min(states.volume());
                tasks.push(
                    scope.spawn(move || states.scan(range, |id, _| u64::from(id) < palette_len)),
                );
            }
            // Report the same first invalid cell regardless of completion order.
            tasks.into_iter().find_map(|task| task.join().unwrap())
        })
    } else {
        states.scan(0..states.volume(), |id, _| u64::from(id) < palette_len)
    };
    if let Some(index) = first {
        let value = u64::from(states.get(index));
        let x = index % size_x;
        let z = (index / size_x) % size_z;
        let y = index / layer;
        return Err(LitematicError::new(
            LitematicErrorCode::InvalidPaletteIndex,
            format!(
                "region '{region_name}' block [{x},{y},{z}] index {index} palette id {value} exceeds palette size {palette_len}"
            ),
        ));
    }

    Ok(())
}

fn parse_block_entities(
    format_version: i32,
    block_entities: NbtList,
    size_abs: [u32; 3],
    region_name: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<Vec<BlockEntity>, LitematicError> {
    let mut by_position: BTreeMap<[u32; 3], BlockEntity> = BTreeMap::new();

    for (index, value) in block_entities.values.into_iter().enumerate() {
        let compound = match value {
            NbtValue::Compound(compound) => compound,
            other => {
                return Err(invalid_block_entity(
                    region_name,
                    format!(
                        "block entity {index} must be a compound, got {}",
                        other.tag_type().as_str()
                    ),
                ));
            }
        };

        let (raw_position, data, fallback_id) = if format_version == 1 {
            let wrapper_position = read_local_position_raw(&compound);
            let wrapper_id = extract_id(&compound);
            let mut wrapper = compound;
            let tile_nbt = match wrapper.entries.remove("TileNBT") {
                Some(NbtValue::Compound(tile_nbt)) => tile_nbt,
                Some(other) => {
                    return Err(invalid_block_entity(
                        region_name,
                        format!(
                            "block entity {index} TileNBT must be a compound, got {}",
                            other.tag_type().as_str()
                        ),
                    ));
                }
                None => {
                    return Err(invalid_block_entity(
                        region_name,
                        format!("block entity {index} is missing TileNBT"),
                    ));
                }
            };
            let raw_position = wrapper_position.or_else(|| read_local_position_raw(&tile_nbt));
            (raw_position, tile_nbt, wrapper_id)
        } else {
            let raw_position = read_local_position_raw(&compound);
            (raw_position, compound, None)
        };

        let raw_position = raw_position.ok_or_else(|| {
            invalid_block_entity(
                region_name,
                format!("block entity {index} is missing a valid x/y/z position"),
            )
        })?;

        let Some(position) = to_local_position(raw_position, size_abs) else {
            diagnostics.push(
                Diagnostic::new(
                    DiagnosticCode::OutOfBoundsBlockEntity,
                    DiagnosticSeverity::Warning,
                    format!(
                        "block entity {index} at {:?} is outside region size {:?} and was dropped",
                        raw_position, size_abs
                    ),
                )
                .with_region(region_name),
            );
            continue;
        };

        let id = extract_id(&data).or(fallback_id).unwrap_or_else(|| {
            diagnostics.push(
                Diagnostic::new(
                    DiagnosticCode::MissingBlockEntityId,
                    DiagnosticSeverity::Warning,
                    format!(
                        "block entity {index} at {position:?} has no id and was labelled unknown"
                    ),
                )
                .with_region(region_name),
            );
            "unknown".to_string()
        });

        let entity = BlockEntity {
            local_pos: position,
            id,
            data,
        };

        if by_position.insert(position, entity).is_some() {
            diagnostics.push(
                Diagnostic::new(
                    DiagnosticCode::DuplicateBlockEntity,
                    DiagnosticSeverity::Warning,
                    format!(
                        "block entity at {position:?} appears more than once; the last entry wins"
                    ),
                )
                .with_region(region_name),
            );
        }
    }

    Ok(by_position.into_values().collect())
}

fn parse_entities(
    format_version: i32,
    entities: NbtList,
    size: [i32; 3],
    size_abs: [u32; 3],
    max_coordinate: i64,
    region_name: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> Vec<Entity> {
    let mut result = Vec::with_capacity(entities.values.len());

    for (index, value) in entities.values.into_iter().enumerate() {
        if let Some(entity) = parse_entity(
            format_version,
            value,
            size,
            size_abs,
            max_coordinate,
            region_name,
            index,
            diagnostics,
        ) {
            result.push(entity);
        }
    }

    result
}

#[allow(clippy::too_many_arguments)]
fn parse_entity(
    format_version: i32,
    value: NbtValue,
    size: [i32; 3],
    size_abs: [u32; 3],
    max_coordinate: i64,
    region_name: &str,
    index: usize,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<Entity> {
    let compound = match value {
        NbtValue::Compound(compound) => compound,
        other => {
            invalid_entity(
                region_name,
                index,
                format!("must be a compound, got {}", other.tag_type().as_str()),
                diagnostics,
            );
            return None;
        }
    };

    let (raw_position, data, fallback_id) = if format_version == 1 {
        let mut wrapper = compound;
        let wrapper_position = read_vec3_f64(&wrapper, "Pos");
        let fallback_id = extract_id(&wrapper);
        let data = match wrapper.entries.remove("EntityData") {
            Some(NbtValue::Compound(data)) => data,
            Some(other) => {
                invalid_entity(
                    region_name,
                    index,
                    format!(
                        "EntityData must be a compound, got {}",
                        other.tag_type().as_str()
                    ),
                    diagnostics,
                );
                return None;
            }
            None => {
                invalid_entity(region_name, index, "is missing EntityData", diagnostics);
                return None;
            }
        };
        (
            wrapper_position.or_else(|| read_vec3_f64(&data, "Pos")),
            data,
            fallback_id,
        )
    } else {
        let position = read_vec3_f64(&compound, "Pos");
        (position, compound, None)
    };

    let Some(raw_position) = raw_position else {
        invalid_entity(region_name, index, "is missing a valid Pos", diagnostics);
        return None;
    };

    let Some(local_pos) = normalize_entity_position(raw_position, size, size_abs, max_coordinate)
    else {
        invalid_entity(
            region_name,
            index,
            "has a non-finite or out-of-range Pos",
            diagnostics,
        );
        return None;
    };

    let id = extract_id(&data)
        .or(fallback_id)
        .and_then(|id| normalize_resource_location(&id))
        .unwrap_or_else(|| {
            diagnostics.push(
                Diagnostic::new(
                    DiagnosticCode::MissingEntityId,
                    DiagnosticSeverity::Warning,
                    format!(
                        "entity {index} has a missing or invalid id and was labelled minecraft:unknown"
                    ),
                )
                .with_region(region_name),
            );
            "minecraft:unknown".to_string()
        });

    let rotation = match read_rotation(&data) {
        Ok(rotation) => rotation,
        Err(()) => {
            invalid_entity(
                region_name,
                index,
                "has an invalid Rotation; using [0, 0]",
                diagnostics,
            );
            [0.0, 0.0]
        }
    };

    let motion = match read_motion(&data) {
        Ok(motion) => motion,
        Err(()) => {
            invalid_entity(
                region_name,
                index,
                "has an invalid Motion; ignoring it",
                diagnostics,
            );
            None
        }
    };

    Some(Entity {
        id,
        local_pos,
        rotation,
        motion,
        data,
    })
}

fn invalid_entity(
    region_name: &str,
    index: usize,
    message: impl Into<String>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    diagnostics.push(
        Diagnostic::new(
            DiagnosticCode::InvalidEntity,
            DiagnosticSeverity::Warning,
            format!("entity {index} {}", message.into()),
        )
        .with_region(region_name),
    );
}

/// Convert Litematica's `Position`-relative entity coordinates to the
/// normalized region min-corner coordinates used by `Region.origin`.
fn normalize_entity_position(
    raw: [f64; 3],
    size: [i32; 3],
    size_abs: [u32; 3],
    max_coordinate: i64,
) -> Option<[f64; 3]> {
    let limit = max_coordinate as f64;
    let mut result = [0.0; 3];

    for axis in 0..3 {
        let value = raw[axis];
        if !value.is_finite() {
            return None;
        }

        let offset = if size[axis] < 0 {
            f64::from(size_abs[axis].checked_sub(1)?)
        } else {
            0.0
        };
        let value = value + offset;
        if !value.is_finite() || value.abs() > limit {
            return None;
        }
        result[axis] = value;
    }

    Some(result)
}

fn read_vec3_f64(compound: &NbtCompound, key: &str) -> Option<[f64; 3]> {
    numeric_list::<3>(compound, key)
}

fn read_rotation(compound: &NbtCompound) -> Result<[f32; 2], ()> {
    if compound.get("Rotation").is_none() {
        return Ok([0.0, 0.0]);
    }
    let values = numeric_list::<2>(compound, "Rotation").ok_or(())?;
    let yaw = values[0] as f32;
    let pitch = values[1] as f32;
    if yaw.is_finite() && pitch.is_finite() {
        Ok([yaw, pitch])
    } else {
        Err(())
    }
}

fn read_motion(compound: &NbtCompound) -> Result<Option<[f64; 3]>, ()> {
    if compound.get("Motion").is_none() {
        return Ok(None);
    }
    numeric_list::<3>(compound, "Motion").map(Some).ok_or(())
}

fn numeric_list<const N: usize>(compound: &NbtCompound, key: &str) -> Option<[f64; N]> {
    let NbtValue::List(list) = compound.get(key)? else {
        return None;
    };
    if list.values.len() != N {
        return None;
    }

    let mut result = [0.0; N];
    for (slot, value) in result.iter_mut().zip(&list.values) {
        *slot = read_f64(value)?;
    }
    Some(result)
}

fn read_f64(value: &NbtValue) -> Option<f64> {
    let value = match value {
        NbtValue::Byte(value) => f64::from(*value),
        NbtValue::Short(value) => f64::from(*value),
        NbtValue::Int(value) => f64::from(*value),
        NbtValue::Long(value) => *value as f64,
        NbtValue::Float(value) => f64::from(*value),
        NbtValue::Double(value) => *value,
        _ => return None,
    };
    value.is_finite().then_some(value)
}

fn read_local_position_raw(compound: &NbtCompound) -> Option<[i64; 3]> {
    if let (Some(x), Some(y), Some(z)) = (compound.get("x"), compound.get("y"), compound.get("z")) {
        return Some([number_to_i64(x)?, number_to_i64(y)?, number_to_i64(z)?]);
    }

    if let Some(NbtValue::List(list)) = compound.get("Pos")
        && list.values.len() == 3
    {
        let mut result = [0i64; 3];
        for (index, value) in list.values.iter().enumerate() {
            result[index] = number_to_i64(value)?;
        }
        return Some(result);
    }

    None
}

fn to_local_position(raw: [i64; 3], size_abs: [u32; 3]) -> Option<[u32; 3]> {
    let mut result = [0u32; 3];
    for axis in 0..3 {
        let value = raw[axis];
        if value < 0 || value >= i64::from(size_abs[axis]) {
            return None;
        }
        result[axis] = u32::try_from(value).ok()?;
    }
    Some(result)
}

fn extract_id(compound: &NbtCompound) -> Option<String> {
    match compound.get("id") {
        Some(NbtValue::String(id)) => Some(id.clone()),
        _ => None,
    }
}

fn invalid_index(region_name: &str, message: impl Into<String>) -> LitematicError {
    LitematicError::new(
        LitematicErrorCode::InvalidPaletteIndex,
        format!("region '{region_name}' {}", message.into()),
    )
}

fn invalid_block_entity(region_name: &str, message: impl Into<String>) -> LitematicError {
    LitematicError::new(
        LitematicErrorCode::InvalidBlockEntity,
        format!("region '{region_name}' {}", message.into()),
    )
}
