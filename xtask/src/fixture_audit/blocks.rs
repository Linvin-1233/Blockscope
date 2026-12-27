use super::inventory::{Geometry, TypeAudit, geometry, inventory};
use super::paths;
use super::registry::{Registry, canonical_id, safe_id};
use blockscope_entity_mesh::{
    EntityContentOptions, EntityMeshDiagnostic, EntityMeshLimits, MISSING_MODEL, MISSING_TEXTURE,
    ScenePreparationOptions, audit_block_entity_reads, check_block_entity_type, has_sign_text,
    has_supplemental_geometry, prepare_entity_mesh,
};
use blockscope_material::{MaterialKind, MaterialSet};
use blockscope_mesh::{
    BlockCatalog, ColorBlockCatalog, EndPortalSurface, SignGeometry, region_palette_id,
};
use blockscope_nbt::NbtValue;
use blockscope_scene::{BlockStateKey, Region, Scene};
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
    #[serde(skip)]
    registered_id: Option<&'static str>,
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
        let preparation = Preparation::run(scene, materials);
        let preparation_error = preparation.as_ref().err().copied();
        let prepared = preparation.unwrap_or_default();
        let mut records = Vec::new();
        for region in &scene.regions {
            // --data-version selects the ordinary entity catalog. A registry
            // observation always belongs to the release saved in the scene.
            let version = if region.data_version != 0 {
                region.data_version
            } else {
                scene.metadata.minecraft_data_version
            };
            for index in 0..region.block_entities.len() {
                let record = Record::inspect(
                    region, index, version, &registry, &colors, materials, &prepared,
                );
                let id = record.registered_id.unwrap_or(&record.id);
                let entry = ids.entry(canonical_id(id)).or_default();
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
        data_version: i32,
        registry: &Registry,
        colors: &ColorBlockCatalog,
        materials: Option<&MaterialSet>,
        prepared: &Preparation,
    ) -> Self {
        let block = &region.block_entities[index];
        let emitted = prepared
            .diagnostics
            .get(&region.name)
            .and_then(|by_index| by_index.get(&index))
            .map_or(&[][..], Vec::as_slice);
        let mut diagnostics = BTreeSet::new();
        let mut diagnostic_paths = BTreeMap::new();
        let release = registry.for_version(data_version);
        let id = safe_id(&block.id).unwrap_or("<invalid>");
        let state = region_palette_id(region, block.world_pos(region.origin))
            .and_then(|i| region.palette.get(i as usize));
        let check = check_block_entity_type(state, block, data_version);
        let canonical = canonical_id(check.registered.unwrap_or(id));
        let registered = release.map(|r| {
            check
                .registered
                .is_some_and(|id| r.types.entries.contains_key(id))
        });
        let mut diagnose = |code, path: &str| {
            diagnostics.insert(code);
            if let Some(path) = paths::public_path(path) {
                diagnostic_paths
                    .entry(code)
                    .or_insert_with(BTreeSet::new)
                    .insert(path);
            }
        };
        if registered.is_none() {
            diagnose("ENTITY_MESH_BLOCK_ENTITY_REGISTRY_UNCHECKED", "dataVersion");
        }
        if let Some(code) = check.diagnostic {
            diagnose(code, "id");
        }
        let name = state.and_then(|s| safe_id(&s.name)).map(canonical_id);
        let valid = state.is_some_and(valid_state)
            && name
                .as_ref()
                .is_some_and(|n| release.is_none_or(|r| r.blocks.entries.contains_key(n)));
        if !valid {
            diagnose("ENTITY_MESH_INVALID_BLOCK_ENTITY_STATE", "state");
        }
        let facing_valid = state.is_none_or(|state| valid_facing(state, check.expected));
        if !facing_valid {
            diagnose("ENTITY_MESH_INVALID_BLOCK_ENTITY_STATE", "state.facing");
        }
        let matched = state.filter(|_| {
            check.diagnostic.is_none()
                && check.registered.is_some()
                && valid
                && facing_valid
                && registered != Some(false)
        });
        let geometry = matched.and_then(|s| geometry(s, colors));
        let material = matched.zip(materials).and_then(|(state, materials)| {
            let resolved = materials.resolve(state);
            let info = materials.info_for(state)?;
            // An ordinary moving piston renders its carried block as a detail.
            // It has no static faces to check for models or textures.
            if name.as_deref() == Some("minecraft:moving_piston") && resolved.model.quads.is_empty()
            {
                return Some(info.kind);
            }
            if info.kind == MaterialKind::Unknown || resolved.model.quads.is_empty() {
                diagnose(MISSING_MODEL, "state");
            } else if !info.textured {
                diagnose(MISSING_TEXTURE, "state");
            }
            Some(info.kind)
        });
        let executed = matched.filter(|state| {
            if SignGeometry::from_state(state).is_some() {
                prepared.signs
            } else {
                prepared.details
            }
        });
        let trace = executed.map_or_else(
            || Ok(BTreeSet::new()),
            |state| audit_block_entity_reads(Some(state), &block.data, data_version),
        );
        let (reads, unchecked_paths) = match trace {
            Ok(mut paths) => {
                // Every successfully prepared gateway enters diagnose_gateway_beam.
                // A long reaches its numeric comparison on the spawning branch
                // or the silent mature branch, never on an unverified release.
                if executed.and_then(EndPortalSurface::from_state)
                    == Some(EndPortalSurface::Gateway)
                    && matches!(block.data.get("Age"), Some(NbtValue::Long(_)))
                    && emitted.iter().all(|d| {
                        d.code != "ENTITY_MESH_MISSING_CONTEXT"
                            || d.message.contains("gateway beam: spawn effect")
                    })
                {
                    paths.insert("Age".into());
                }
                let unchecked = paths::unchecked(&block.data, &paths);
                (paths, unchecked)
            }
            Err(error) => {
                diagnostics.insert(error.code.as_str());
                (BTreeSet::new(), BTreeSet::from(["<unchecked>".into()]))
            }
        };
        for diagnostic in emitted {
            diagnostics.insert(diagnostic.code);
            let locations =
                paths::locations(diagnostic, &canonical, block.local_pos, &block.data, &reads);
            if !locations.is_empty() {
                diagnostic_paths
                    .entry(diagnostic.code)
                    .or_default()
                    .extend(locations);
            }
        }
        Self {
            region: region.name.clone(),
            index,
            local_pos: block.local_pos,
            data_version,
            id: id.to_owned(),
            registered_id: check.registered,
            state: state
                .filter(|s| valid_state(s))
                .map(BlockStateKey::canonical)
                .or_else(|| name.clone()),
            expected_id: check.expected.map(str::to_owned),
            registered,
            geometry,
            material,
            consumed_paths: paths::disclosed_reads(&reads),
            unchecked_paths,
            diagnostics,
            diagnostic_paths,
        }
    }
}

fn valid_facing(state: &BlockStateKey, owner: Option<&str>) -> bool {
    let Some(value) = state.properties.get("facing") else {
        return true;
    };
    let horizontal = matches!(value.as_str(), "north" | "south" | "east" | "west");
    match owner.and_then(|id| id.strip_prefix("minecraft:")) {
        Some("shulker_box" | "barrel" | "dispenser" | "dropper" | "command_block" | "piston") => {
            horizontal || matches!(value.as_str(), "up" | "down")
        }
        Some("hopper") => horizontal || value == "down",
        Some("sign" | "hanging_sign" | "skull" | "banner") => {
            state.name.contains("_wall_") && horizontal
        }
        Some(
            "bed"
            | "chest"
            | "trapped_chest"
            | "ender_chest"
            | "furnace"
            | "smoker"
            | "blast_furnace"
            | "beehive"
            | "campfire"
            | "lectern"
            | "comparator"
            | "bell"
            | "vault"
            | "shelf"
            | "copper_golem_statue"
            | "chiseled_bookshelf"
            | "decorated_pot"
            | "calibrated_sculk_sensor",
        ) => horizontal,
        _ => false,
    }
}

fn valid_state(state: &BlockStateKey) -> bool {
    safe_id(&state.name).is_some()
        && state.properties.iter().all(|(key, value)| {
            let v = value.as_str();
            match key.as_str() {
                "rotation" => v.parse::<u8>().is_ok_and(|n| n < 16),
                "dusted" => v.parse::<u8>().is_ok_and(|n| n < 4),
                "attached" | "has_book" | "waterlogged" => matches!(v, "true" | "false"),
                "part" if state.name.ends_with("_bed") => matches!(v, "head" | "foot"),
                "type" if state.name.ends_with("chest") => matches!(v, "single" | "left" | "right"),
                _ => safe_id(key).is_some() && safe_id(v).is_some(),
            }
        })
}

#[derive(Default)]
struct Preparation {
    signs: bool,
    details: bool,
    diagnostics: BTreeMap<String, BTreeMap<usize, Vec<EntityMeshDiagnostic>>>,
}

impl Preparation {
    fn run(scene: &Scene, materials: Option<&MaterialSet>) -> Result<Self, &'static str> {
        let content = EntityContentOptions {
            include_entities: false,
            include_block_entity_details: true,
        };
        if !has_supplemental_geometry(scene, content) {
            return Ok(Self::default());
        }
        // Preserve the NBT budget before resource preparation. None validates
        // the tree without running any field decoder.
        for region in &scene.regions {
            let version = if region.data_version == 0 {
                scene.metadata.minecraft_data_version
            } else {
                region.data_version
            };
            for block in &region.block_entities {
                let state = region_palette_id(region, block.world_pos(region.origin))
                    .and_then(|i| region.palette.get(i as usize));
                let check = check_block_entity_type(state, block, version);
                if check.diagnostic.is_none() && check.registered.is_some() {
                    audit_block_entity_reads(None, &block.data, version)
                        .map_err(|e| e.code.as_str())?;
                }
            }
        }
        let prepared = prepare_entity_mesh(
            scene,
            materials,
            None,
            &EntityMeshLimits::default(),
            content,
            ScenePreparationOptions::default().max_texture_bytes,
        )
        .map_err(|e| e.code)?;
        let mut result = Self {
            signs: has_sign_text(scene) && prepared.resources.text.fonts_loaded != 0,
            details: prepared.mesh.statistics.block_entities != 0,
            ..Self::default()
        };
        for diagnostic in prepared.mesh.diagnostics {
            result
                .diagnostics
                .entry(diagnostic.region.clone())
                .or_default()
                .entry(diagnostic.entity_index)
                .or_default()
                .push(diagnostic);
        }
        Ok(result)
    }
}
