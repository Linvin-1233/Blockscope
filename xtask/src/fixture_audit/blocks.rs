use super::inventory::{Geometry, TypeAudit, geometry, inventory};
use super::paths;
use super::registry::{Registry, canonical_id, owner, safe_id};
use blockscope_entity_mesh::{
    EntityContentOptions, EntityMeshLimits, MISSING_MODEL, MISSING_TEXTURE,
    ScenePreparationOptions, audit_block_entity_reads, prepare_entity_mesh,
};
use blockscope_material::{MaterialKind, MaterialSet};
use blockscope_mesh::{BlockCatalog, ColorBlockCatalog, region_palette_id};
use blockscope_scene::{BlockEntity, BlockStateKey, Region, Scene};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BlockAudit {
    schema_version: u32,
    registry: Registry,
    registered: usize,
    observed: usize,
    geometry_implemented: usize,
    version_verified: usize,
    reviewed: usize,
    complete: bool,
    jar_supplied: bool,
    preparation_error: Option<&'static str>,
    ids: BTreeMap<String, TypeAudit>,
    records: Vec<Record>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    region: String,
    index: usize,
    local_pos: [u32; 3],
    data_version: i32,
    id: String,
    state: Option<String>,
    expected_id: Option<String>,
    registered: Option<bool>,
    geometry: Option<Geometry>,
    material: Option<MaterialKind>,
    consumed_paths: BTreeSet<String>,
    unchecked_paths: BTreeSet<String>,
    diagnostics: BTreeSet<&'static str>,
    diagnostic_paths: BTreeMap<&'static str, BTreeSet<String>>,
}

impl BlockAudit {
    pub fn build(scene: &Scene, registry: Registry, materials: Option<&MaterialSet>) -> Self {
        let colors = ColorBlockCatalog::default();
        let mut ids = inventory(&registry, &colors);
        let registered = ids.len();
        let geometry_implemented = ids
            .values()
            .filter(|id| id.geometry_implemented == Some(true))
            .count();
        let version_verified = ids.values().filter(|id| id.version_verified).count();
        let reviewed = ids.values().filter(|id| id.reviewed).count();
        let mut records = Vec::new();
        for region in &scene.regions {
            // --data-version selects the ordinary entity catalog. A registry
            // observation always belongs to the release saved in the scene.
            let version = if region.data_version != 0 {
                region.data_version
            } else {
                scene.metadata.minecraft_data_version
            };
            for (index, block) in region.block_entities.iter().enumerate() {
                let record =
                    Record::inspect(region, index, block, version, &registry, &colors, materials);
                let entry = ids.entry(canonical_id(&record.id)).or_default();
                entry.observed += 1;
                entry
                    .consumed_paths
                    .extend(record.consumed_paths.iter().cloned());
                entry
                    .unchecked_paths
                    .extend(record.unchecked_paths.iter().cloned());
                records.push(record);
            }
        }
        let preparation_error = collect_diagnostics(scene, materials, &mut records);
        let complete = !records.is_empty()
            && registry.complete
            && registered > 0
            && registered == geometry_implemented
            && registered == version_verified
            && registered == reviewed
            && preparation_error.is_none()
            && ids.values().all(|id| id.observed != 0)
            && records.iter().all(|record| {
                record.registered == Some(true)
                    && record.unchecked_paths.is_empty()
                    && record.diagnostics.is_empty()
            });
        Self {
            schema_version: 1,
            registry,
            registered,
            observed: records.len(),
            geometry_implemented,
            version_verified,
            reviewed,
            complete,
            jar_supplied: materials.is_some(),
            preparation_error,
            ids,
            records,
        }
    }

    pub fn print(&self) {
        println!(
            "block entities: {} observed, {} registered types ({} / {} registries)",
            self.observed,
            self.registered,
            self.registry.available_versions,
            self.registry.versions.len()
        );
        println!(
            "  geometry implemented: {}, version verified: {}, reviewed: {}, complete: {}",
            self.geometry_implemented, self.version_verified, self.reviewed, self.complete
        );
        if let Some(code) = self.preparation_error {
            println!("  detail preparation failed: {code}");
        }
        for record in self
            .records
            .iter()
            .filter(|r| !r.diagnostics.is_empty() || !r.unchecked_paths.is_empty())
            .take(20)
        {
            println!(
                "  {:?} #{} {:?} {} on {} (data version {}) {:?}: {} unchecked paths",
                record.region,
                record.index,
                record.local_pos,
                record.id,
                record.state.as_deref().unwrap_or("<invalid>"),
                record.data_version,
                record.diagnostics,
                record.unchecked_paths.len()
            );
        }
    }
}

impl Record {
    fn inspect(
        region: &Region,
        index: usize,
        block: &BlockEntity,
        data_version: i32,
        registry: &Registry,
        colors: &ColorBlockCatalog,
        materials: Option<&MaterialSet>,
    ) -> Self {
        let mut diagnostics = BTreeSet::new();
        let mut diagnostic_paths = BTreeMap::new();
        let release = registry.for_version(data_version);
        let id = safe_id(&block.id).unwrap_or("<invalid>");
        let canonical = canonical_id(id);
        let registered = release.map(|r| r.types.entries.contains_key(&canonical));
        let mut diagnose = |code, path: &str| {
            diagnostics.insert(code);
            diagnostic_paths.insert(code, BTreeSet::from([path.to_owned()]));
        };
        match registered {
            Some(false) => diagnose("ENTITY_MESH_UNKNOWN_BLOCK_ENTITY", "id"),
            None => diagnose("ENTITY_MESH_BLOCK_ENTITY_REGISTRY_UNCHECKED", "dataVersion"),
            _ => {}
        }
        let state = region_palette_id(region, block.world_pos(region.origin))
            .and_then(|i| region.palette.get(i as usize));
        let name = state.and_then(|s| safe_id(&s.name)).map(canonical_id);
        let expected_id = name
            .as_deref()
            .and_then(owner)
            .filter(|id| release.is_none_or(|r| r.types.entries.contains_key(*id)));
        let valid = state.is_some_and(valid_state)
            && name
                .as_ref()
                .is_some_and(|n| release.is_none_or(|r| r.blocks.entries.contains_key(n)));
        if !valid {
            diagnose("ENTITY_MESH_INVALID_BLOCK_ENTITY_STATE", "state");
        }
        let paired = expected_id == Some(&canonical);
        if !paired {
            diagnose("ENTITY_MESH_BLOCK_ENTITY_MISMATCH", "id");
        }
        let matched = state.filter(|_| paired && valid && registered != Some(false));
        let (consumed_paths, unchecked_paths) =
            match audit_block_entity_reads(matched, &block.data, data_version) {
                Ok(paths) => {
                    let unchecked = paths::unchecked(&block.data, &paths);
                    (paths, unchecked)
                }
                Err(error) => {
                    diagnostics.insert(error.code.as_str());
                    (BTreeSet::new(), BTreeSet::from(["<unchecked>".into()]))
                }
            };
        let geometry = matched.and_then(|s| geometry(s, colors));
        let material = matched.zip(materials).and_then(|(state, materials)| {
            let resolved = materials.resolve(state);
            let info = materials.info_for(state)?;
            if info.kind == MaterialKind::Unknown || resolved.model.quads.is_empty() {
                diagnostics.insert(MISSING_MODEL);
            } else if !info.textured {
                diagnostics.insert(MISSING_TEXTURE);
            }
            Some(info.kind)
        });
        Self {
            region: region.name.clone(),
            index,
            local_pos: block.local_pos,
            data_version,
            id: id.to_owned(),
            state: state
                .filter(|s| valid_state(s))
                .map(BlockStateKey::canonical)
                .or_else(|| name.clone()),
            expected_id: expected_id.map(str::to_owned),
            registered,
            geometry,
            material,
            consumed_paths,
            unchecked_paths,
            diagnostics,
            diagnostic_paths,
        }
    }
}

fn valid_state(state: &BlockStateKey) -> bool {
    safe_id(&state.name).is_some()
        && state.properties.iter().all(|(key, value)| {
            let v = value.as_str();
            match key.as_str() {
                "facing" => matches!(v, "north" | "south" | "east" | "west" | "up" | "down"),
                "rotation" => v.parse::<u8>().is_ok_and(|n| n < 16),
                "dusted" => v.parse::<u8>().is_ok_and(|n| n < 4),
                "attached" | "has_book" | "waterlogged" => matches!(v, "true" | "false"),
                "part" if state.name.ends_with("_bed") => matches!(v, "head" | "foot"),
                "type" if state.name.ends_with("chest") => matches!(v, "single" | "left" | "right"),
                _ => safe_id(key).is_some() && safe_id(v).is_some(),
            }
        })
}

fn collect_diagnostics(
    scene: &Scene,
    materials: Option<&MaterialSet>,
    records: &mut [Record],
) -> Option<&'static str> {
    if records.is_empty() {
        return None;
    }
    if records
        .iter()
        .any(|r| r.diagnostics.contains("ENTITY_MESH_LIMIT"))
    {
        return Some("ENTITY_MESH_LIMIT");
    }
    let prepared = match prepare_entity_mesh(
        scene,
        materials,
        None,
        &EntityMeshLimits::default(),
        EntityContentOptions {
            include_entities: false,
            include_block_entity_details: true,
        },
        ScenePreparationOptions::default().max_texture_bytes,
    ) {
        Ok(prepared) => prepared,
        Err(error) => return Some(error.code),
    };
    // The preparation messages and resource paths can contain user-controlled
    // data. Keep stable codes and safe locations in the original Scene.
    let mut offsets = BTreeMap::new();
    for (i, record) in records.iter().enumerate() {
        if record.index == 0 {
            offsets.insert(record.region.clone(), i);
        }
    }
    for diagnostic in prepared.mesh.diagnostics {
        let i = offsets[&diagnostic.region] + diagnostic.entity_index;
        let record = &mut records[i];
        record.diagnostics.insert(diagnostic.code);
        if let Some(path) = paths::diagnostic(&diagnostic.message) {
            record
                .diagnostic_paths
                .entry(diagnostic.code)
                .or_default()
                .insert(path.to_owned());
        }
    }
    None
}
