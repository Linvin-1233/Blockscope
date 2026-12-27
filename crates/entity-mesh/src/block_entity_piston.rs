use super::{DetailOutput, INVALID_STATE, compound, copy_texture, name, string};
use crate::diagnostics::MISSING_MODEL;
use crate::{EntityMeshError, EntityMeshErrorCode, EntityQuad, Transform};
use blockscope_material::{
    AssetSource, MaterialError, MaterialErrorCode, MaterialKind, MaterialSet, MaterialSnapshot,
    TextureSet,
};
use blockscope_mesh::{BlockCatalog, NO_TEXTURE};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::BlockStateKey;
use std::collections::BTreeMap;

// The saved legacy facing index is also used by the newer piston ValueInput codec.
const DIRECTIONS: [(&str, [f64; 3]); 6] = [
    ("down", [0.0, -1.0, 0.0]),
    ("up", [0.0, 1.0, 0.0]),
    ("north", [0.0, 0.0, -1.0]),
    ("south", [0.0, 0.0, 1.0]),
    ("west", [-1.0, 0.0, 0.0]),
    ("east", [1.0, 0.0, 0.0]),
];

struct SavedMotion {
    carried: BlockStateKey,
    facing: [f64; 3],
    progress: f32,
    extending: bool,
    source: bool,
}

type InvalidField = (&'static str, &'static str);

impl SavedMotion {
    fn decode(
        data: &NbtCompound,
        read: &mut impl FnMut(std::fmt::Arguments<'_>),
    ) -> Result<Option<Self>, InvalidField> {
        let fields = ["blockState", "facing", "progress", "extending", "source"];
        if fields.iter().all(|key| data.get(key).is_none()) {
            return Ok(None);
        }
        let carried = carried_state(data.get("blockState"), read)?;
        let facing = match data.get("facing") {
            Some(NbtValue::Int(value @ 0..=5)) => {
                read(format_args!("facing"));
                DIRECTIONS[*value as usize].1
            }
            _ => return Err(("facing", "expected a saved direction index in 0..=5")),
        };
        let progress = match data.get("progress") {
            Some(NbtValue::Float(value)) if (0.0..=1.0).contains(value) => {
                read(format_args!("progress"));
                *value
            }
            _ => return Err(("progress", "expected a finite saved float in 0..=1")),
        };
        let mut flag = |key| match data.get(key) {
            Some(NbtValue::Byte(value @ 0..=1)) => {
                read(format_args!("{key}"));
                Ok(*value == 1)
            }
            _ => Err((key, "expected a saved boolean byte")),
        };
        let extending = flag("extending")?;
        let source = flag("source")?;
        if source && !extending && !carried.is_air() && !is_piston_part(&carried) {
            return Err(("blockState", "a retracting source requires a piston state"));
        }
        Ok(Some(Self {
            carried,
            facing,
            progress,
            extending,
            source,
        }))
    }
}

fn is_piston_part(state: &BlockStateKey) -> bool {
    matches!(
        state.name.as_str(),
        "minecraft:piston" | "minecraft:sticky_piston" | "minecraft:piston_head"
    )
}

fn valid_resource_id(name: &str) -> bool {
    let (namespace, path) = name.split_once(':').unwrap_or(("minecraft", name));
    let valid = |value: &str| {
        !value.is_empty()
            && value.bytes().all(|b| {
                b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-' | b'.')
            })
    };
    valid(namespace)
        && path
            .split('/')
            .all(|part| valid(part) && !matches!(part, "." | ".."))
}

fn carried_state(
    value: Option<&NbtValue>,
    read: &mut impl FnMut(std::fmt::Arguments<'_>),
) -> Result<BlockStateKey, InvalidField> {
    let data = compound(value).ok_or(("blockState", "expected a saved block-state compound"))?;
    let block = string(data.get("Name"))
        .filter(|name| valid_resource_id(name))
        .ok_or(("blockState.Name", "expected a valid block resource ID"))?;
    read(format_args!("blockState.Name"));
    let block = if block.contains(':') {
        block.to_owned()
    } else {
        format!("minecraft:{block}")
    };
    if block == "minecraft:moving_piston" {
        return Err((
            "blockState.Name",
            "a moving piston cannot carry another moving piston",
        ));
    }
    let mut result = BlockStateKey::simple(block);
    if let Some(properties) = data.get("Properties") {
        let properties = compound(Some(properties)).ok_or((
            "blockState.Properties",
            "expected a compound of property strings",
        ))?;
        for (key, value) in &properties.entries {
            let value = string(Some(value))
                .filter(|value| !value.is_empty())
                .ok_or((
                    "blockState.Properties",
                    "expected nonempty property strings",
                ))?;
            if is_piston_part(&result) && !valid_piston_property(key, value) {
                return Err(("blockState.Properties", "invalid saved piston property"));
            }
            read(format_args!("blockState.Properties.{key}"));
            result.properties.insert(key.clone(), value.to_owned());
        }
    }
    if is_piston_part(&result) {
        result
            .properties
            .entry("facing".into())
            .or_insert_with(|| "north".into());
        if name(&result) == "piston_head" {
            result
                .properties
                .entry("type".into())
                .or_insert_with(|| "normal".into());
        }
    }
    Ok(result)
}

fn valid_piston_property(key: &str, value: &str) -> bool {
    match key {
        "facing" => DIRECTIONS.iter().any(|(face, _)| *face == value),
        "type" => matches!(value, "normal" | "sticky"),
        "short" | "extended" => matches!(value, "true" | "false"),
        _ => true,
    }
}

#[cfg(feature = "fixture-audit")]
pub(super) fn audit_reads(data: &NbtCompound, read: &mut impl FnMut(std::fmt::Arguments<'_>)) {
    let _ = SavedMotion::decode(data, read);
}

pub(super) struct Models<'a> {
    base_materials: Option<&'a MaterialSnapshot>,
    materials: Option<MaterialSet>,
    remap: BTreeMap<u16, u16>,
}

impl<'a> Models<'a> {
    pub(super) fn new(base_materials: Option<&'a MaterialSnapshot>) -> Self {
        Self {
            base_materials,
            materials: None,
            remap: BTreeMap::new(),
        }
    }

    pub(super) fn append(
        &mut self,
        output: &mut DetailOutput,
        source: &AssetSource,
        textures: &mut TextureSet,
        state: &BlockStateKey,
        data: &NbtCompound,
    ) -> Result<(), EntityMeshError> {
        if name(state) != "moving_piston" {
            return Ok(());
        }
        let motion = match SavedMotion::decode(data, &mut |_| {}) {
            Ok(Some(motion)) if !motion.carried.is_air() => motion,
            Ok(_) => return Ok(()),
            Err((field, reason)) => {
                output.diagnostic(INVALID_STATE, format!("{field}: {reason}"));
                return Ok(());
            }
        };

        if !motion.carried.name.starts_with("minecraft:") {
            output.diagnostic(
                MISSING_MODEL,
                "blockState: unsupported carried block namespace",
            );
            return Ok(());
        }
        if !output.visible {
            return Ok(());
        }
        let old_quads = output.quads.len();
        // PistonMovingBlockEntity loads saved progress into both interpolation endpoints.
        let mut carried = motion.carried;
        let offset = f64::from(if motion.extending {
            motion.progress - 1.0
        } else {
            1.0 - motion.progress
        });
        let moving = Transform::translation(motion.facing.map(|axis| axis * offset));
        if name(&carried) == "piston_head" {
            carried
                .properties
                .insert("short".into(), (motion.progress <= 0.5).to_string());
            self.append_model(output, source, textures, &carried, moving)?;
        } else if motion.source && !motion.extending {
            let head = BlockStateKey::new(
                "minecraft:piston_head",
                BTreeMap::from([
                    ("facing".into(), carried.properties["facing"].clone()),
                    (
                        "type".into(),
                        if name(&carried) == "sticky_piston" {
                            "sticky"
                        } else {
                            "normal"
                        }
                        .into(),
                    ),
                    ("short".into(), (motion.progress >= 0.5).to_string()),
                ]),
            );
            self.append_model(output, source, textures, &head, moving)?;
            carried.properties.insert("extended".into(), "true".into());
            self.append_model(output, source, textures, &carried, Transform::IDENTITY)?;
        } else {
            if is_piston_part(&carried) {
                carried
                    .properties
                    .entry("extended".into())
                    .or_insert_with(|| "false".into());
            }
            self.append_model(output, source, textures, &carried, moving)?;
        }
        if output.quads.len() > old_quads {
            // The ordinary moving piston has no base faces, but a pack can supply them.
            let base = match self.base_materials.filter(|base| base.contains(state)) {
                Some(base) => base.resolve(state),
                None => self.materials.as_ref().unwrap().resolve(state),
            };
            source.check_texture_budget().map_err(asset_error)?;
            output.replaces_base |= !base.model.quads.is_empty();
        }
        Ok(())
    }

    fn append_model(
        &mut self,
        output: &mut DetailOutput,
        source: &AssetSource,
        textures: &mut TextureSet,
        state: &BlockStateKey,
        placement: Transform,
    ) -> Result<(), EntityMeshError> {
        if self.materials.is_none() {
            self.materials =
                Some(MaterialSet::open(source.fork().map_err(asset_error)?).map_err(asset_error)?);
        }
        let materials = self.materials.as_ref().unwrap();
        let block = materials.resolve(state);
        source.check_texture_budget().map_err(asset_error)?;
        let is_pack_model = materials
            .info_for(state)
            .is_some_and(|info| info.kind == MaterialKind::PackModel);
        // There is no shape fallback for piston heads or bases. The color
        // catalog's default cube cannot stand in for either of these parts.
        if !is_pack_model && (!block.known || is_piston_part(state)) {
            output.diagnostic(
                MISSING_MODEL,
                "blockState: local moving block model unavailable",
            );
            return Ok(());
        }
        let prepared_textures = materials.textures();
        let mut missing_texture = false;
        for model_quad in &block.model.quads {
            let mut quad = EntityQuad::from_model_quad(model_quad, 1.0 / 16.0, block.layer);
            if quad.texture == NO_TEXTURE {
                missing_texture = true;
                quad.color = block.color.to_array();
            } else {
                quad.texture =
                    copy_texture(textures, &prepared_textures, quad.texture, &mut self.remap)?;
            }
            quad.transform(placement);
            output.quads.push(quad);
        }
        if missing_texture {
            output.missing_texture("blockState");
        }
        Ok(())
    }
}

fn asset_error(error: MaterialError) -> EntityMeshError {
    if error.code == MaterialErrorCode::AssetLimit {
        EntityMeshError::limit(error.message)
    } else {
        EntityMeshError::new(EntityMeshErrorCode::Internal, error.message)
    }
}
