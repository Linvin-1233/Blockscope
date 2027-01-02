use crate::block_entity_registry::{
    BLOCK_ENTITY_MISMATCH, UNKNOWN_BLOCK_ENTITY, check_block_entity_type,
};
use crate::diagnostics::{
    EntityMeshDiagnostic, MISSING_ITEM, MISSING_MODEL, MISSING_SPECIAL, MISSING_TEXTURE,
};
use crate::mesh::{FaceMode, PageIndex, page_origin};
use crate::snapshot::Summary;
use crate::{EntityMesh, EntityMeshError, EntityMeshLimits, EntityQuad, PageBuilder, Transform};
use blockscope_item::{ItemSnapshot, ItemStack};
use blockscope_material::{AssetSource, MaterialSnapshot, TextureSet};
use blockscope_mesh::{BillboardMode, BlockModel, MeshPage, NO_TEXTURE, RenderLayer};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::{BlockEntity, BlockStateKey, Region, Scene};
use blockscope_text::TextSnapshot;
use std::collections::{BTreeMap, BTreeSet};

mod display_kinds;
mod displays;
mod items;
#[cfg(test)]
mod more_tests;
mod neighbors;
mod owners;
pub(crate) use owners::{BlockDetailOwners, block_detail_owners};
#[cfg(test)]
mod nested_tests;
mod piston;
mod profile;
mod surfaces;
mod test_instance;
#[cfg(test)]
mod test_instance_tests;
#[cfg(test)]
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
    // Only commit after all records and texture remaps succeed.
    let mut summary = Summary {
        statistics: mesh.statistics.clone(),
        bounds: mesh.bounds,
        diagnostics: Vec::new(),
    };
    let mut merged = mesh.textures.clone();
    let (pages, replacements) = prepare_details(
        scene,
        source,
        base_materials,
        items,
        text,
        limits,
        &mut summary,
        &mut merged,
        DetailTarget::Full {
            pages: mesh.pages.len(),
            quads: mesh.pages.iter().map(|p| p.quads.len()).sum(),
        },
    )?;
    mesh.pages.extend(pages);
    mesh.statistics = summary.statistics;
    mesh.textures = merged;
    mesh.bounds = summary.bounds;
    mesh.diagnostics.extend(summary.diagnostics);
    Ok(replacements)
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum DetailRecord {
    Block(usize, usize),
    Marker(usize, usize, usize),
}

#[derive(Default)]
pub(crate) struct DetailSnapshot {
    pub(crate) index: PageIndex<DetailRecord>,
    layers: BTreeMap<(usize, usize), Vec<surfaces::Layer>>,
    displays: Option<displays::DisplaySnapshot>,
    pistons: piston::Snapshot,
    textures: TextureSet,
    remap: BTreeMap<u16, u16>,
    pub requires_cpu: bool,
    pub uses_portal: bool,
}

impl DetailSnapshot {
    pub(crate) fn replay<E: From<EntityMeshError>>(
        &self,
        scene: &Scene,
        items: &ItemSnapshot,
        text: Option<&TextSnapshot>,
        emit: impl FnMut([i32; 3], &EntityQuad, FaceMode) -> Result<(), E>,
    ) -> Result<(), E> {
        self.replay_pages(scene, items, text, self.index.pages.iter(), emit)
    }

    pub(crate) fn replay_pages<'a, E: From<EntityMeshError>>(
        &self,
        scene: &Scene,
        items: &ItemSnapshot,
        text: Option<&TextSnapshot>,
        pages: impl Iterator<Item = (&'a [i32; 3], &'a (usize, Vec<DetailRecord>))>,
        mut emit: impl FnMut([i32; 3], &EntityQuad, FaceMode) -> Result<(), E>,
    ) -> Result<(), E> {
        // TextureSet shares pixels and reuses existing IDs when appending the
        // same item/display snapshot. Only the per-replay lookup is mutable.
        let mut textures = self.textures.clone();
        for (&origin, (_, records)) in pages {
            for &record in records {
                let (r, index) = match record {
                    DetailRecord::Block(r, index) | DetailRecord::Marker(r, index, _) => (r, index),
                };
                let region = &scene.regions[r];
                let block = &region.block_entities[index];
                let world = block.world_pos(region.origin);
                let placement = Transform::translation(world.map(|x| x as f64));
                if let DetailRecord::Marker(_, _, i) = record {
                    let pos = test_instance::position(&block.data, i).ok_or_else(|| {
                        EntityMeshError::transform("saved marker changed after preparation")
                    })?;
                    let original = scene
                        .metadata
                        .original_origin
                        .ok_or_else(|| EntityMeshError::transform("missing saved marker origin"))?;
                    for mut q in test_instance::error_fill(pos, original, world) {
                        q.transform(placement);
                        // An inflated marker may straddle several page boundaries.
                        if page_origin(q.positions[0])? == origin {
                            emit(origin, &q, FaceMode::Fixed)?;
                        }
                    }
                    continue;
                }
                let state = state_at(region, block.local_pos)
                    .ok_or_else(|| EntityMeshError::transform("missing prepared detail state"))?;
                let mut output = DetailOutput::new(true);
                if let Some(layers) = self.layers.get(&(r, index)) {
                    surfaces::emit(&mut output, state, layers);
                }
                let v = version(scene, region);
                let mut submit = |mut q: EntityQuad, mode: FaceMode| {
                    if q.texture != NO_TEXTURE {
                        q.texture = *self
                            .remap
                            .get(&q.texture)
                            .ok_or_else(|| EntityMeshError::texture("unprepared detail texture"))?;
                    }
                    q.transform(placement);
                    emit(origin, &q, mode.transformed(placement))
                };
                displays::append(
                    &mut output,
                    &mut textures,
                    self.displays.as_ref(),
                    (r, index),
                    items,
                    text,
                    state,
                    &block.data,
                    v,
                    |_, quad, mode| submit(quad, mode),
                )?;
                let mut submit = |quad| submit(quad, FaceMode::Fixed);
                self.pistons
                    .replay(&mut output, state, &block.data, &mut submit)?;
                for q in output.quads.drain(..) {
                    submit(q)?;
                }
                items::emit(
                    &mut output,
                    &mut textures,
                    items,
                    state,
                    &block.data,
                    v,
                    |_, quad| submit(quad),
                )?;
            }
        }
        Ok(())
    }
}

pub(crate) enum DetailTarget<'a> {
    Full { pages: usize, quads: usize },
    Stream(&'a mut DetailSnapshot),
}

fn detail_limits(
    limits: &EntityMeshLimits,
    old_pages: usize,
    old_quads: usize,
) -> Result<EntityMeshLimits, EntityMeshError> {
    let old_vertices = old_quads
        .checked_mul(4)
        .ok_or_else(|| EntityMeshError::limit("vertex count overflow"))?;
    Ok(EntityMeshLimits {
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
            .checked_sub(old_pages)
            .ok_or_else(|| EntityMeshError::limit("existing mesh exceeds page limit"))?,
    })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn prepare_details(
    scene: &Scene,
    source: &AssetSource,
    base_materials: Option<&MaterialSnapshot>,
    items: &ItemSnapshot,
    text: Option<&TextSnapshot>,
    limits: &EntityMeshLimits,
    summary: &mut Summary,
    merged: &mut TextureSet,
    mut target: DetailTarget<'_>,
) -> Result<(Vec<MeshPage>, BTreeSet<[i64; 3]>), EntityMeshError> {
    let (old_pages, old_quads) = match &target {
        DetailTarget::Full { pages, quads } => (*pages, *quads),
        DetailTarget::Stream(_) => (
            summary.statistics.pages as usize,
            summary.statistics.quads as usize,
        ),
    };
    let remaining = detail_limits(limits, old_pages, old_quads)?;
    let mut quad_budget = remaining.max_quads.min(remaining.max_vertices / 4);
    let mut builder = PageBuilder::new(remaining.clone());
    let mut records = usize::try_from(summary.statistics.entities)
        .map_err(|_| EntityMeshError::limit("existing entity count exceeds platform budget"))?;
    let owners = owners::prepare(scene, limits.max_entities.saturating_sub(records))?;
    let displays = displays::prepare(scene, source, limits)?;
    let neighbors = neighbors::prepare(scene, limits.max_pages)?;
    let mut piston_models = piston::Models::new(base_materials);
    let mut textures = TextureSet::new();
    let mut replacements = BTreeSet::new();
    let mut texture_order = Vec::new();
    let mut used = BTreeSet::new();
    let mut diagnostics = Vec::new();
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
            let world_pos = b.world_pos(r.origin);
            let visible = owners.owns(r_index, world_pos);
            // Validation shares the visible texture caches. Only geometry from
            // the owning record reaches the page index and texture remap.
            let (mut output, layers) =
                surfaces::prepare(source, &mut textures, state, &b.data, v, visible);
            if let DetailTarget::Stream(plan) = &mut target
                && !layers.is_empty()
            {
                plan.layers.insert((r_index, index), layers);
            }
            surfaces::diagnose_portal(&mut output, source, merged, state)?;
            neighbors::validate(&mut output, neighbors.as_ref(), state, world_pos);
            let world = world_pos.map(|p| p as f64);
            let placement = Transform::translation(world);
            let before = summary.statistics.quads;
            summary.statistics.block_entities += 1;
            let mut submit =
                |record: DetailRecord, mut q: EntityQuad, textures: &TextureSet, mode: FaceMode| {
                    if !visible {
                        return Ok(());
                    }
                    quad_budget = quad_budget.checked_sub(1).ok_or_else(|| {
                        EntityMeshError::limit(
                            "block detail geometry exceeds cumulative quad/vertex budget",
                        )
                    })?;
                    q.transform(placement);
                    let mode = mode.transformed(placement);
                    crate::snapshot::grow_billboard_bounds(&mut summary.bounds, mode, &q);
                    let origin = page_origin(match record {
                        DetailRecord::Marker(..) => q.positions[0],
                        DetailRecord::Block(..) => world,
                    })?;
                    match &mut target {
                        DetailTarget::Full { .. } => builder.push_face(origin, &q, mode)?,
                        DetailTarget::Stream(plan) => {
                            plan.index.push(&remaining, origin, record)?;
                            plan.requires_cpu |= q.billboard != BillboardMode::None
                                || textures.entity_texture_pass(q.texture).is_some();
                            plan.uses_portal |= textures.portal_inputs(q.texture).is_some();
                        }
                    }
                    if q.texture != NO_TEXTURE && used.insert(q.texture) {
                        texture_order.push(q.texture);
                    }
                    summary.statistics.add_quad(q.layer);
                    for p in &q.positions {
                        for (axis, coordinate) in p.iter().enumerate() {
                            let bounds = &mut summary.bounds;
                            bounds.min[axis] = bounds.min[axis].min(coordinate.floor() as i64);
                            bounds.max_exclusive[axis] =
                                bounds.max_exclusive[axis].max(coordinate.ceil() as i64);
                        }
                    }
                    Ok::<_, EntityMeshError>(())
                };
            let record = DetailRecord::Block(r_index, index);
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
                |textures, quad, mode| submit(record, quad, textures, mode),
            )?;
            let mut submit = |record, quad, textures: &TextureSet| {
                submit(record, quad, textures, FaceMode::Fixed)
            };
            // A moving piston never has the buffered surfaces of other details.
            // Send its baked model faces directly through the shared geometry budget.
            piston_models.append(
                &mut output,
                source,
                &mut textures,
                state,
                &b.data,
                |textures, quad| submit(record, quad, textures),
            )?;
            if visible && output.replaces_base {
                replacements.insert(world_pos);
            }
            if name(state) == "test_instance_block" {
                let original = scene.metadata.original_origin;
                test_instance::visit(&mut output, &b.data, v, original, |i, pos, origin| {
                    for quad in test_instance::error_fill(pos, origin, world_pos) {
                        submit(DetailRecord::Marker(r_index, index, i), quad, &textures)?;
                    }
                    Ok(())
                })?;
            }
            for q in output.quads.drain(..) {
                submit(record, q, &textures)?;
            }
            items::emit(
                &mut output,
                &mut textures,
                items,
                state,
                &b.data,
                v,
                |textures, quad| submit(record, quad, textures),
            )?;
            summary.statistics.rendered_block_entities +=
                u64::from(summary.statistics.quads != before);
            for (code, message) in output.diagnostics {
                diagnostics.push(block_diagnostic(r, b, index, code, &message));
            }
        }
    }
    // Portal metadata precedes all detail IDs; append those in first-use order,
    // independent of the origin order used to replay geometry.
    let mut remap = BTreeMap::new();
    for id in texture_order {
        copy_texture(merged, &textures, id, &mut remap)?;
    }
    let mut pages = builder.finish();
    let page_count = match target {
        DetailTarget::Full { .. } => {
            for q in pages.iter_mut().flat_map(|p| &mut p.quads) {
                if q.texture != NO_TEXTURE {
                    q.texture = remap[&q.texture];
                }
            }
            pages.len()
        }
        DetailTarget::Stream(plan) => {
            plan.textures = textures;
            plan.remap = remap;
            plan.displays = displays;
            plan.pistons = piston_models.snapshot;
            plan.index.pages.len()
        }
    };
    summary.statistics.pages = (old_pages + page_count) as u64;
    let statistics = &mut summary.statistics;
    for d in &diagnostics {
        match d.code {
            MISSING_ITEM | MISSING_MODEL => statistics.missing_models += 1,
            MISSING_SPECIAL => statistics.missing_special_handlers += 1,
            MISSING_TEXTURE => statistics.missing_textures += 1,
            INVALID_STATE | BLOCK_ENTITY_MISMATCH => statistics.malformed += 1,
            UNKNOWN_BLOCK_ENTITY => statistics.unknown += 1,
            _ => (),
        }
    }
    diagnostics.sort_by(|a, b| {
        (&a.region, a.entity_index, a.code).cmp(&(&b.region, b.entity_index, b.code))
    });
    summary.diagnostics.extend(diagnostics);
    Ok((pages, replacements))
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
