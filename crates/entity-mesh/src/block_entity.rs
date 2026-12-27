use crate::block_entity_registry::{
    BLOCK_ENTITY_MISMATCH, UNKNOWN_BLOCK_ENTITY, check_block_entity_type,
};
use crate::diagnostics::{
    EntityMeshDiagnostic, MISSING_ITEM, MISSING_MODEL, MISSING_SPECIAL, MISSING_TEXTURE,
};
use crate::{EntityMesh, EntityMeshError, EntityMeshLimits, EntityQuad, PageBuilder, Transform};
use blockscope_item::{ItemSnapshot, ItemStack};
use blockscope_material::{AssetSource, MaterialSnapshot, TextureSet};
use blockscope_mesh::{BlockModel, NO_TEXTURE, RenderLayer, region_palette_id};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::{BlockEntity, BlockStateKey, Region, Scene};
use blockscope_text::TextSnapshot;
use std::collections::{BTreeMap, BTreeSet};

#[path = "block_entity_display_kinds.rs"]
mod display_kinds;
#[path = "block_entity_displays.rs"]
mod displays;
#[path = "block_entity_items.rs"]
mod items;
#[cfg(test)]
#[path = "block_entity_more_tests.rs"]
mod more_tests;
#[path = "block_entity_neighbors.rs"]
mod neighbors;
#[cfg(test)]
#[path = "block_entity_nested_tests.rs"]
mod nested_tests;
#[path = "block_entity_piston.rs"]
mod piston;
#[path = "block_entity_profile.rs"]
mod profile;
#[path = "block_entity_surfaces.rs"]
mod surfaces;
#[path = "block_entity_test_instance.rs"]
mod test_instance;
#[cfg(test)]
#[path = "block_entity_tests.rs"]
mod tests;

pub(crate) const INVALID_STATE: &str = "ENTITY_MESH_INVALID_BLOCK_ENTITY_STATE";
pub(crate) const MISSING_CONTEXT: &str = "ENTITY_MESH_MISSING_CONTEXT";
pub(crate) const UNKNOWN_PATTERN: &str = "ENTITY_MESH_UNKNOWN_PATTERN";
pub(crate) const UNAVAILABLE_PROFILE: &str = "ENTITY_MESH_UNAVAILABLE_PROFILE";

pub(crate) fn compound(value: Option<&NbtValue>) -> Option<&NbtCompound> {
    match value? {
        NbtValue::Compound(value) => Some(value),
        _ => None,
    }
}
pub(crate) fn string(value: Option<&NbtValue>) -> Option<&str> {
    match value? {
        NbtValue::String(value) => Some(value),
        _ => None,
    }
}
pub(crate) fn integer(value: Option<&NbtValue>) -> Option<i64> {
    match value? {
        NbtValue::Byte(v) => Some(i64::from(*v)),
        NbtValue::Short(v) => Some(i64::from(*v)),
        NbtValue::Int(v) => Some(i64::from(*v)),
        NbtValue::Long(v) => Some(*v),
        _ => None,
    }
}
pub(crate) fn state_at(region: &Region, pos: [u32; 3]) -> Option<&BlockStateKey> {
    let [x, y, z] = pos;
    let [w, h, d] = region.size;
    if x >= w || y >= h || z >= d {
        return None;
    }
    let index = u64::from(x) + u64::from(w) * (u64::from(z) + u64::from(d) * u64::from(y));
    region.palette.get(region.states.get(index) as usize)
}
pub(crate) fn validate_nbt(data: &NbtCompound) -> Result<(), EntityMeshError> {
    const MAX_NODES: usize = 65_536;
    if data.len() > MAX_NODES {
        return Err(EntityMeshError::limit(
            "block detail NBT node budget exceeded",
        ));
    }
    let mut values: Vec<_> = data.entries.values().map(|value| (value, 0usize)).collect();
    let mut nodes = 0usize;
    while let Some((value, depth)) = values.pop() {
        nodes += 1;
        if depth >= 64 || nodes > MAX_NODES {
            return Err(EntityMeshError::limit(
                "block detail NBT depth/node budget exceeded",
            ));
        }
        let count = match value {
            NbtValue::Compound(data) => data.len(),
            NbtValue::List(list) => list.values.len(),
            _ => 0,
        };
        if count > MAX_NODES.saturating_sub(nodes).saturating_sub(values.len()) {
            return Err(EntityMeshError::limit(
                "block detail NBT pending-node budget exceeded",
            ));
        }
        match value {
            NbtValue::Compound(data) => {
                values.extend(data.entries.values().map(|v| (v, depth + 1)))
            }
            NbtValue::List(list) => values.extend(list.values.iter().map(|v| (v, depth + 1))),
            _ => (),
        }
    }
    Ok(())
}
pub(crate) fn version(scene: &Scene, region: &Region) -> i32 {
    if region.data_version == 0 {
        scene.metadata.minecraft_data_version
    } else {
        region.data_version
    }
}

pub(crate) fn dispatch_state<'a>(
    region: &'a Region,
    record: &BlockEntity,
    version: i32,
) -> Result<Option<&'a BlockStateKey>, (&'static str, Option<&'static str>)> {
    let state = state_at(region, record.local_pos);
    let check = check_block_entity_type(state, record, version);
    if let Some(code) = check.diagnostic {
        Err((code, check.expected))
    } else {
        Ok(state.filter(|_| check.registered.is_some()))
    }
}

// Only report scalar paths from the decoder branch that actually ran. Other
// handlers have no read trace yet; their input remains unchecked in xtask.
#[cfg(feature = "fixture-audit")]
pub fn audit_block_entity_reads(
    state: Option<&BlockStateKey>,
    data: &NbtCompound,
    version: i32,
) -> Result<BTreeSet<String>, EntityMeshError> {
    validate_nbt(data)?;
    let mut paths = BTreeSet::new();
    let Some(state) = state else { return Ok(paths) };
    let mut read = |path: std::fmt::Arguments<'_>| {
        paths.insert(path.to_string());
    };
    if blockscope_mesh::SignGeometry::from_state(state).is_some() {
        for back in [false, true] {
            crate::sign::components_with_reads(data, back, &mut read);
        }
    } else if name(state) == "moving_piston" {
        piston::audit_reads(data, &mut read);
    } else if supported(state, data) {
        items::visible_items_with_reads(state, data, version, &mut read);
    }
    Ok(paths)
}

pub(crate) fn name(state: &BlockStateKey) -> &str {
    state.name.strip_prefix("minecraft:").unwrap_or(&state.name)
}
pub(crate) fn facing(state: &BlockStateKey) -> f64 {
    match state
        .properties
        .get("facing")
        .map(String::as_str)
        .unwrap_or("north")
    {
        "south" => 0.0,
        "west" => 90.0,
        "east" => 270.0,
        _ => 180.0,
    }
}
fn supported(state: &BlockStateKey, data: &NbtCompound) -> bool {
    if state.name.contains(':') && !state.name.starts_with("minecraft:") {
        return false;
    }
    let n = name(state);
    neighbors::is_paired_chest(state)
        || (n == "beacon" && matches!(data.get("Levels"), Some(NbtValue::Int(1..=4))))
        || n.ends_with("_banner")
        || n.ends_with("_head")
        || n.ends_with("_skull")
        || matches!(
            n,
            "decorated_pot"
                | "lectern"
                | "enchanting_table"
                | "campfire"
                | "soul_campfire"
                | "suspicious_sand"
                | "suspicious_gravel"
                | "moving_piston"
                | "spawner"
                | "trial_spawner"
                | "vault"
                | "end_portal"
                | "end_gateway"
                | "test_instance_block"
        )
        || n.ends_with("_shelf")
}
/// Whether records need the append pass for visible details or diagnostics.
/// Ordinary and hanging sign text are already emitted by `build_entity_mesh`.
pub fn has_block_entity_details(scene: &Scene) -> bool {
    scene.regions.iter().any(|r| {
        let v = version(scene, r);
        r.block_entities
            .iter()
            .any(|b| match dispatch_state(r, b, v) {
                Ok(state) => state.is_some_and(|state| supported(state, &b.data)),
                Err(_) => true,
            })
    })
}
/// Only visible display slots are prepared; container inventories never enter this list.
pub fn collect_block_entity_item_stacks(scene: &Scene) -> Vec<(ItemStack, i32)> {
    let mut result = Vec::new();
    for r in &scene.regions {
        let v = version(scene, r);
        for b in &r.block_entities {
            let Ok(Some(state)) = dispatch_state(r, b, v) else {
                continue;
            };
            if !supported(state, &b.data) {
                continue;
            }
            if validate_nbt(&b.data).is_err() {
                continue;
            }
            result.extend(
                items::visible_items(state, &b.data, v)
                    .into_iter()
                    .map(|i| (i.stack, v)),
            );
            result.extend(displays::collect_items(state, &b.data, v));
        }
    }
    result
}

pub(crate) fn collect_block_entity_text_components(
    scene: &Scene,
) -> Vec<blockscope_text::TextComponent> {
    let mut result = Vec::new();
    for region in &scene.regions {
        let version = version(scene, region);
        for block in &region.block_entities {
            let Ok(Some(state)) = dispatch_state(region, block, version) else {
                continue;
            };
            result.extend(displays::collect_texts(state, &block.data, version));
        }
    }
    result
}

pub(crate) struct DetailOutput {
    pub quads: Vec<EntityQuad>,
    pub diagnostics: Vec<(&'static str, String)>,
    pub replaces_base: bool,
    pub visible: bool,
}
impl DetailOutput {
    pub fn new(visible: bool) -> Self {
        Self {
            quads: Vec::new(),
            diagnostics: Vec::new(),
            replaces_base: false,
            visible,
        }
    }
    pub fn diagnostic(&mut self, code: &'static str, message: impl Into<String>) {
        self.diagnostics.push((code, message.into()));
    }
    pub fn missing_texture(&mut self, field: &str) {
        self.diagnostic(
            MISSING_TEXTURE,
            format!("{field}: local texture resource unavailable"),
        );
    }
}

#[derive(Default)]
pub(crate) struct BlockDetailOwners(Option<BTreeMap<[i64; 3], usize>>);

impl BlockDetailOwners {
    pub(crate) fn owns(&self, region: usize, position: [i64; 3]) -> bool {
        self.0
            .as_ref()
            .is_none_or(|owners| owners.get(&position) == Some(&region))
    }
}

pub(crate) fn block_detail_owners(
    scene: &Scene,
    mut remaining_records: usize,
    positions: impl Iterator<Item = Option<[i64; 3]>>,
) -> Result<BlockDetailOwners, EntityMeshError> {
    if scene.regions.len() <= 1 {
        return Ok(BlockDetailOwners::default());
    }
    // Index only exact record positions. Removing resolved cells also keeps
    // overlapping earlier regions from revisiting positions they cannot own.
    let mut pending = BTreeMap::<_, BTreeMap<_, BTreeSet<_>>>::new();
    for position in positions {
        remaining_records = remaining_records
            .checked_sub(1)
            .ok_or_else(|| EntityMeshError::limit("block detail record limit exceeded"))?;
        if let Some([x, y, z]) = position {
            pending
                .entry(x)
                .or_default()
                .entry(y)
                .or_default()
                .insert(z);
        }
    }

    let mut owners = BTreeMap::new();
    for (index, region) in scene.regions.iter().enumerate().rev() {
        if pending.is_empty() {
            break;
        }
        let [min_x, min_y, min_z] = region.origin;
        let [max_x, max_y, max_z] =
            std::array::from_fn(|a| region.origin[a] + i64::from(region.size[a]));
        for _ in pending.extract_if(min_x..max_x, |&x, ys| {
            for _ in ys.extract_if(min_y..max_y, |&y, zs| {
                for z in zs.extract_if(min_z..max_z, |&z| {
                    region_palette_id(region, [x, y, z]).is_some()
                }) {
                    owners.insert([x, y, z], index);
                }
                zs.is_empty()
            }) {}
            ys.is_empty()
        }) {}
    }
    Ok(BlockDetailOwners(Some(owners)))
}

/// Prepare local resources first, then append only immutable snapshot geometry.
/// This does not add saved entities or alter the scene, its hash, or entity counts.
pub fn append_block_entity_details(
    scene: &Scene,
    source: &AssetSource,
    items: &ItemSnapshot,
    text: Option<&TextSnapshot>,
    mesh: &mut EntityMesh,
    limits: &EntityMeshLimits,
) -> Result<BTreeSet<[i64; 3]>, EntityMeshError> {
    append_block_entity_details_with_materials(scene, source, None, items, text, mesh, limits)
}

pub(crate) fn append_block_entity_details_with_materials(
    scene: &Scene,
    source: &AssetSource,
    base_materials: Option<&MaterialSnapshot>,
    items: &ItemSnapshot,
    text: Option<&TextSnapshot>,
    mesh: &mut EntityMesh,
    limits: &EntityMeshLimits,
) -> Result<BTreeSet<[i64; 3]>, EntityMeshError> {
    if !has_block_entity_details(scene) {
        return Ok(BTreeSet::new());
    }
    let mut records = usize::try_from(mesh.statistics.entities)
        .map_err(|_| EntityMeshError::limit("existing entity count exceeds platform budget"))?;
    let positions = scene.regions.iter().flat_map(|region| {
        let v = version(scene, region);
        region.block_entities.iter().filter_map(move |block| {
            match dispatch_state(region, block, v) {
                Ok(Some(state)) if supported(state, &block.data) => {
                    Some(Some(block.world_pos(region.origin)))
                }
                Err(_) => Some(None),
                _ => None,
            }
        })
    });
    let owners = block_detail_owners(
        scene,
        limits.max_entities.saturating_sub(records),
        positions,
    )?;
    let displays = displays::prepare(scene, source, limits)?;
    let neighbors = neighbors::prepare(scene)?;
    let mut piston_models = piston::Models::new(base_materials);
    let mut textures = TextureSet::new();
    let mut merged = mesh.textures.clone();
    let mut prepared = Vec::new();
    let mut diagnostics = Vec::new();
    let mut block_entities = 0u64;
    let mut prepared_quads = mesh.pages.iter().map(|p| p.quads.len()).sum::<usize>();
    for (r_index, r) in scene.regions.iter().enumerate() {
        let v = version(scene, r);
        for (index, b) in r.block_entities.iter().enumerate() {
            let state = match dispatch_state(r, b, v) {
                Ok(Some(state)) if supported(state, &b.data) => Ok(state),
                Err(check) => Err(check),
                _ => continue,
            };
            records = records
                .checked_add(1)
                .ok_or_else(|| EntityMeshError::limit("block detail record overflow"))?;
            if records > limits.max_entities {
                return Err(EntityMeshError::limit("block detail record limit exceeded"));
            }
            let state = match state {
                Ok(state) => state,
                Err((code, expected)) => {
                    let message = match (code, expected) {
                        (BLOCK_ENTITY_MISMATCH, Some(expected)) => {
                            format!("id: saved type does not match block type {expected}")
                        }
                        (BLOCK_ENTITY_MISMATCH, None) => {
                            "id: block state does not accept this saved type".into()
                        }
                        _ => format!("id: unregistered block entity type at data version {v}"),
                    };
                    diagnostics.push(block_diagnostic(r, b, index, code, &message));
                    continue;
                }
            };
            validate_nbt(&b.data)?;
            block_entities += 1;
            let world_pos = b.world_pos(r.origin);
            let visible = owners.owns(r_index, world_pos);
            // Validation shares the visible texture caches. Only geometry from
            // the owning record reaches the pack and texture remap below.
            let mut output = surfaces::prepare(source, &mut textures, state, &b.data, v, visible)?;
            let placed_markers = name(state) == "test_instance_block";
            if placed_markers {
                test_instance::append(
                    &mut output,
                    &b.data,
                    v,
                    world_pos,
                    scene.metadata.original_origin,
                );
            }
            surfaces::diagnose_portal(&mut output, source, &mut merged, state)?;
            neighbors::validate(&mut output, neighbors.as_ref(), state, world_pos);
            items::append(&mut output, &mut textures, items, state, &b.data, v)?;
            displays::append(
                &mut output,
                &mut textures,
                displays.as_ref(),
                (r_index, index),
                items,
                text,
                state,
                &b.data,
                v,
            )?;
            piston_models.append(&mut output, source, &mut textures, state, &b.data)?;
            diagnostics.extend(
                output
                    .diagnostics
                    .drain(..)
                    .map(|(code, message)| block_diagnostic(r, b, index, code, &message)),
            );
            if !visible {
                continue;
            }
            prepared_quads = prepared_quads
                .checked_add(output.quads.len())
                .ok_or_else(|| EntityMeshError::limit("block detail quad count overflow"))?;
            if prepared_quads > limits.max_quads || prepared_quads > limits.max_vertices / 4 {
                return Err(EntityMeshError::limit(
                    "block detail geometry exceeds cumulative quad/vertex budget",
                ));
            }
            let world = world_pos.map(|p| p as f64);
            let placement = Transform::translation(world);
            for q in &mut output.quads {
                q.transform(placement);
            }
            prepared.push((world_pos, world, placed_markers, output));
        }
    }
    // Limits are cumulative with the caller's existing geometry, not reset for details.
    let old_quads: usize = mesh.pages.iter().map(|p| p.quads.len()).sum();
    let old_vertices = old_quads
        .checked_mul(4)
        .ok_or_else(|| EntityMeshError::limit("vertex count overflow"))?;
    let remaining = EntityMeshLimits {
        max_entities: limits.max_entities,
        max_quads: limits
            .max_quads
            .checked_sub(old_quads)
            .ok_or_else(|| EntityMeshError::limit("existing mesh exceeds quad limit"))?,
        max_vertices: limits
            .max_vertices
            .checked_sub(old_vertices)
            .ok_or_else(|| EntityMeshError::limit("existing mesh exceeds vertex limit"))?,
        max_pages: limits
            .max_pages
            .checked_sub(mesh.pages.len())
            .ok_or_else(|| EntityMeshError::limit("existing mesh exceeds page limit"))?,
    };
    let mut builder = PageBuilder::new(remaining);
    let mut remap = BTreeMap::new();
    let mut bounds = mesh.bounds;
    let mut replacements = BTreeSet::new();
    let mut rendered_block_entities = 0u64;
    for (world_pos, world, placed_markers, output) in prepared {
        rendered_block_entities += u64::from(!output.quads.is_empty());
        if output.replaces_base {
            replacements.insert(world_pos);
        }
        for mut q in output.quads {
            if q.texture != NO_TEXTURE {
                q.texture = copy_texture(&mut merged, &textures, q.texture, &mut remap)?;
            }
            // Saved test errors can be far outside the source block's page.
            let page_anchor = if placed_markers {
                q.positions[0]
            } else {
                world
            };
            let origin = builder.page_origin(page_anchor)?;
            builder.push_entity(origin, &q)?;
            for p in &q.positions {
                for (axis, coordinate) in p.iter().enumerate() {
                    bounds.min[axis] = bounds.min[axis].min(coordinate.floor() as i64);
                    bounds.max_exclusive[axis] =
                        bounds.max_exclusive[axis].max(coordinate.ceil() as i64);
                }
            }
        }
    }
    let pages = builder.finish();
    for page in &pages {
        for q in &page.quads {
            mesh.statistics.quads += 1;
            mesh.statistics.vertices += 4;
            match q.layer {
                RenderLayer::Opaque => mesh.statistics.opaque_quads += 1,
                RenderLayer::Cutout => mesh.statistics.cutout_quads += 1,
                RenderLayer::Translucent => mesh.statistics.translucent_quads += 1,
            }
        }
    }
    for d in &diagnostics {
        match d.code {
            MISSING_ITEM | MISSING_MODEL => mesh.statistics.missing_models += 1,
            MISSING_SPECIAL => mesh.statistics.missing_special_handlers += 1,
            MISSING_TEXTURE => mesh.statistics.missing_textures += 1,
            INVALID_STATE | BLOCK_ENTITY_MISMATCH => mesh.statistics.malformed += 1,
            UNKNOWN_BLOCK_ENTITY => mesh.statistics.unknown += 1,
            _ => (),
        }
    }
    mesh.statistics.block_entities += block_entities;
    mesh.statistics.rendered_block_entities += rendered_block_entities;
    mesh.pages.extend(pages);
    mesh.statistics.pages = mesh.pages.len() as u64;
    mesh.textures = merged;
    mesh.bounds = bounds;
    diagnostics.sort_by(|a, b| {
        (&a.region, a.entity_index, a.code).cmp(&(&b.region, b.entity_index, b.code))
    });
    mesh.diagnostics.extend(diagnostics);
    Ok(replacements)
}

pub(crate) fn missing_static_skull_diagnostic(
    region: &Region,
    record: &BlockEntity,
    index: usize,
    version: i32,
    materials: &MaterialSnapshot,
) -> Option<EntityMeshDiagnostic> {
    if materials.textures().missing_paths().is_empty() {
        return None;
    }
    let state = dispatch_state(region, record, version).ok()??;
    let atlas = surfaces::missing_static_skull_atlas(state, materials)?;
    Some(block_diagnostic(
        region,
        record,
        index,
        MISSING_TEXTURE,
        &format!("texture: skull atlas {atlas} unavailable; saved base geometry is retained"),
    ))
}

fn block_diagnostic(
    region: &Region,
    record: &BlockEntity,
    index: usize,
    code: &'static str,
    message: &str,
) -> EntityMeshDiagnostic {
    let id = if record.id.len() <= 128
        && record
            .id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_:-./".contains(&c))
    {
        &record.id
    } else {
        "<invalid>"
    };
    EntityMeshDiagnostic::new(
        &region.name,
        id,
        None,
        index,
        code,
        format!("block {:?}: {message}", record.local_pos),
    )
}
pub(crate) fn copy_texture(
    target: &mut TextureSet,
    source: &TextureSet,
    id: u16,
    remap: &mut BTreeMap<u16, u16>,
) -> Result<u16, EntityMeshError> {
    if id == NO_TEXTURE {
        return Ok(NO_TEXTURE);
    }
    if let Some(id) = remap.get(&id) {
        return Ok(*id);
    }
    let mapped = target.append_texture(source, id).ok_or_else(|| {
        EntityMeshError::texture("block detail texture budget exceeded or invalid texture ID")
    })?;
    remap.insert(id, mapped);
    Ok(mapped)
}
pub(crate) fn model_quads(
    model: &BlockModel,
    texture: u16,
    transform: Transform,
) -> Vec<EntityQuad> {
    model
        .quads
        .iter()
        .map(|q| {
            let mut q = EntityQuad::from_model_quad(q, 1.0 / 16.0, RenderLayer::Cutout);
            q.texture = texture;
            q.transform(transform);
            q
        })
        .collect()
}
