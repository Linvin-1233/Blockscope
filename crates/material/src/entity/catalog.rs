use crate::entity::report::{EntityMaterialDiagnostics, EntityMaterialReport};
use crate::entity::snapshot::EntitySnapshot;
use crate::entity::tint::resolve_tint;
use crate::entity::types::{
    EntityMaterialKey, EntityMaterialKind, EntityTexture, ResolvedEntityMaterial,
};
use crate::source::AssetSource;
use crate::texture::{EntityTexturePass, TextureSet};
use crate::util::strip_namespace;
use crate::{MaterialError, MaterialErrorCode};
use blockscope_entity::{
    EntityCatalog, PaintingVariant, PartsVariant, ResolvedEntity, ResolvedModel, VariantModel,
    dragon_render_state,
};
use blockscope_mesh::Rgba;
use blockscope_nbt::NbtValue;
use blockscope_scene::{Entity, Region, Scene};
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write;
use std::sync::Arc;

const KNOWN_FALLBACK: Rgba = Rgba::rgb(0x9E, 0x9E, 0x9E);

/// The data version an entity in `region` resolves with: the region's own
/// `DataVersion` when the file carries one, otherwise the scene metadata. This
/// mirrors the rule `blockscope-entity-mesh` uses to look materials up.
fn region_data_version(scene: &Scene, region: &Region) -> i32 {
    if region.data_version != 0 {
        region.data_version
    } else {
        scene.metadata.minecraft_data_version
    }
}

/// A mutable entity material set that loads textures from an asset source.
pub struct EntityMaterialSet {
    catalog: &'static EntityCatalog,
    source: AssetSource,
    textures: RefCell<TextureSet>,
    resolved: RefCell<HashMap<EntityMaterialKey, Arc<ResolvedEntityMaterial>>>,
    diagnostics: RefCell<EntityMaterialDiagnostics>,
}

impl EntityMaterialSet {
    pub fn open(source: AssetSource) -> Result<Self, MaterialError> {
        let catalog = EntityCatalog::builtin().map_err(|error| {
            MaterialError::new(MaterialErrorCode::ModelInvalid, error.to_string())
        })?;
        Ok(Self::open_with_catalog(source, catalog))
    }

    pub fn open_with_catalog(source: AssetSource, catalog: &'static EntityCatalog) -> Self {
        let textures = RefCell::new(TextureSet::for_source(&source));
        Self {
            catalog,
            source,
            textures,
            resolved: RefCell::new(HashMap::new()),
            diagnostics: RefCell::new(EntityMaterialDiagnostics::default()),
        }
    }

    pub fn resolve(&self, entity: &Entity, data_version: i32) -> Arc<ResolvedEntityMaterial> {
        let resolved = self.catalog.resolve(entity, data_version);
        let key = key_for(&resolved, entity, data_version);

        if let Some(material) = self.resolved.borrow().get(&key) {
            return material.clone();
        }

        let diagnostics = self.diagnostics.borrow().clone();
        let material = Arc::new(self.resolve_uncached(&resolved, entity, data_version));
        if self.source.check_texture_budget().is_ok() {
            self.resolved
                .borrow_mut()
                .insert(key, Arc::clone(&material));
        } else {
            *self.diagnostics.borrow_mut() = diagnostics;
        }
        material
    }

    pub fn snapshot(&self, scene: &Scene) -> EntitySnapshot {
        for region in &scene.regions {
            // The mesh builder resolves entities with the region's own
            // `DataVersion` when it has one, so the snapshot has to be keyed the
            // same way or the lookup misses and the entity is dropped.
            let data_version = region_data_version(scene, region);
            for entity in &region.entities {
                self.resolve(entity, data_version);
            }
        }

        self.snapshot_prepared()
    }

    /// Freeze only entries explicitly resolved by the caller.
    pub fn snapshot_prepared(&self) -> EntitySnapshot {
        let resolved = self.resolved.borrow().clone();
        let textures = self.textures.borrow().clone();
        let diagnostics = self.diagnostics();
        EntitySnapshot::new(self.catalog, resolved, textures, diagnostics)
    }

    pub fn textures(&self) -> std::cell::Ref<'_, TextureSet> {
        self.textures.borrow()
    }

    pub fn diagnostics(&self) -> EntityMaterialDiagnostics {
        let mut diagnostics = self.diagnostics.borrow().clone();
        diagnostics.missing_textures = self.textures.borrow().missing();
        diagnostics
    }

    pub fn report(&self, scene: &Scene) -> EntityMaterialReport {
        let mut report = EntityMaterialReport::default();

        for region in &scene.regions {
            let data_version = region_data_version(scene, region);
            for entity in &region.entities {
                let material = self.resolve(entity, data_version);
                report.total_entities += 1;
                match &material.kind {
                    EntityMaterialKind::Parts => report.parts += 1,
                    EntityMaterialKind::Painting { .. } => report.painting += 1,
                    EntityMaterialKind::Billboard { .. } => report.billboard += 1,
                    EntityMaterialKind::Block => report.block += 1,
                    EntityMaterialKind::Item => report.item += 1,
                    EntityMaterialKind::Display => report.display += 1,
                    EntityMaterialKind::Special => report.special += 1,
                }
                if material
                    .textures
                    .iter()
                    .any(|texture| texture.texture.is_some())
                {
                    report.textured += 1;
                }
            }
        }

        let diagnostics = self.diagnostics();
        report.missing_textures = diagnostics.missing_textures;
        report.fallback_materials = diagnostics.fallback_materials;
        report
    }

    fn resolve_uncached(
        &self,
        resolved: &ResolvedEntity,
        entity: &Entity,
        data_version: i32,
    ) -> ResolvedEntityMaterial {
        let known = resolved.known;
        let fallback_color = if known { KNOWN_FALLBACK } else { Rgba::MAGENTA };
        let mut textures = Vec::new();
        let mut invalid_tints = 0u64;

        let kind = match &resolved.variant.model {
            VariantModel::Parts(parts) => {
                self.resolve_parts(
                    parts,
                    entity,
                    data_version,
                    &mut textures,
                    &mut invalid_tints,
                );
                EntityMaterialKind::Parts
            }
            VariantModel::Painting(painting) => {
                let size = self.resolve_painting(painting, entity, &mut textures);
                match size {
                    Some(size) => EntityMaterialKind::Painting {
                        width: size.width,
                        height: size.height,
                    },
                    None => EntityMaterialKind::Painting {
                        width: 1,
                        height: 1,
                    },
                }
            }
            VariantModel::Billboard(billboard) => {
                let (tint, valid) = resolve_tint(billboard.tint.as_ref(), &entity.data);
                if !valid {
                    invalid_tints += 1;
                }
                let path = self.catalog.texture_path(&billboard.texture, data_version);
                textures.push(self.load_texture(path, tint));
                EntityMaterialKind::Billboard {
                    width: billboard.size[0],
                    height: billboard.size[1],
                }
            }
            VariantModel::Block(_) => EntityMaterialKind::Block,
            VariantModel::Item(_) => EntityMaterialKind::Item,
            VariantModel::Display(_) => EntityMaterialKind::Display,
            VariantModel::Special(_) => EntityMaterialKind::Special,
        };

        let mut diagnostics = self.diagnostics.borrow_mut();
        diagnostics.resolved += 1;
        if textures.iter().any(|texture| texture.texture.is_some()) {
            diagnostics.textured += 1;
        }
        diagnostics.invalid_tints += invalid_tints;
        if !known {
            diagnostics.fallback_materials += 1;
        }

        ResolvedEntityMaterial {
            entity_id: resolved.entity_type.id.clone(),
            variant_id: resolved.variant.id.clone(),
            kind,
            textures,
            fallback_color,
            known,
        }
    }

    fn resolve_parts(
        &self,
        parts: &PartsVariant,
        entity: &Entity,
        data_version: i32,
        textures: &mut Vec<EntityTexture>,
        invalid_tints: &mut u64,
    ) {
        let selected = selected_texture_paths(parts, entity);
        for (index, path) in selected.iter().enumerate() {
            let tint = parts
                .texture_tints
                .get(index)
                .and_then(|tint| tint.as_ref())
                .or(parts.tint.as_ref());
            let (tint, valid) = resolve_tint(tint, &entity.data);
            if !valid {
                *invalid_tints += 1;
            }
            match path {
                Some(path) => {
                    let path = self.catalog.texture_path(path, data_version);
                    textures.push(self.load_texture(path, tint));
                }
                None => textures.push(EntityTexture {
                    path: String::new(),
                    texture: None,
                    tint,
                    transparent: false,
                    missing: false,
                    optional: true,
                }),
            }
        }
        if let Some(dragon) = dragon_render_state(entity, data_version)
            && let [body, eyes] = textures.as_mut_slice()
            && body.path == "entity/enderdragon/dragon"
            && eyes.path == "entity/enderdragon/dragon_eyes"
        {
            let mut atlas = self.textures.borrow_mut();
            if let Some(id) = eyes.texture {
                eyes.texture = atlas.insert_entity_texture_pass(
                    id,
                    EntityTexturePass::DragonEyes {
                        additive: dragon.additive_eyes,
                    },
                    data_version,
                );
            }
            let mut body_pass = EntityTexturePass::DragonBody;
            let mut explosion = None;
            if let Some(ticks) = dragon.death_ticks.filter(|&ticks| ticks > 0) {
                let phase = ticks as f32 / 200.0;
                let path = "entity/enderdragon/dragon_exploding";
                let mask = atlas.load(&self.source, path);
                match mask {
                    Some(mask) if dragon.dissolve_mask => {
                        body_pass = EntityTexturePass::DragonDissolve {
                            mask,
                            threshold: ((1.0 - phase) * 255.0).floor() as i32 as u8,
                        };
                    }
                    Some(mask) => {
                        body_pass = EntityTexturePass::DragonDecal;
                        explosion = Some(EntityTexture {
                            path: path.into(),
                            texture: atlas.insert_entity_texture_pass(
                                mask,
                                EntityTexturePass::DragonExplosion {
                                    threshold: (phase * 255.0) as i32 as u8,
                                },
                                data_version,
                            ),
                            transparent: atlas.has_transparency(mask),
                            tint: Rgba::WHITE,
                            missing: false,
                            optional: false,
                        });
                    }
                    None => {}
                }
            }
            if let Some(id) = body.texture {
                body.texture = atlas.insert_entity_texture_pass(id, body_pass, data_version);
            }
            textures.extend(explosion);
        }
    }

    fn resolve_painting<'a>(
        &self,
        painting: &'a PaintingVariant,
        entity: &Entity,
        textures: &mut Vec<EntityTexture>,
    ) -> Option<&'a blockscope_entity::PaintingSize> {
        let (motive, _) = selected_motive(painting, entity);
        let size = painting
            .motives
            .get(motive)
            .or_else(|| painting.motives.get(&painting.default_motive))?;
        textures.push(self.load_texture(&size.texture, Rgba::WHITE));
        textures.push(self.load_texture("painting/back", Rgba::WHITE));
        Some(size)
    }

    fn load_texture(&self, path: &str, tint: Rgba) -> EntityTexture {
        let mut textures = self.textures.borrow_mut();
        // The stand sheet was renamed without changing its UV layout.
        let texture = if path == "entity/armorstand/wood" {
            textures.load_either(&self.source, path, "entity/armorstand/armorstand")
        } else {
            textures.load(&self.source, path)
        };
        let transparent = texture.is_some_and(|id| textures.has_transparency(id));
        EntityTexture {
            path: path.to_string(),
            texture,
            tint,
            transparent,
            missing: texture.is_none(),
            optional: false,
        }
    }
}

fn selected_texture_paths(parts: &PartsVariant, entity: &Entity) -> Vec<Option<String>> {
    let mut selected: Vec<Option<String>> = parts.textures.iter().cloned().map(Some).collect();
    for selector in &parts.texture_selectors {
        if let Some(slot) = selected.get_mut(selector.slot) {
            *slot = selector_value(selector, entity);
        }
    }
    selected
}

fn selector_value(
    selector: &blockscope_entity::TextureSelector,
    entity: &Entity,
) -> Option<String> {
    let key = selector
        .source
        .get(&entity.data)
        .and_then(|value| selector_key(selector, value));
    key.and_then(|key| selector_case(&selector.cases, &key).cloned())
        .or_else(|| selector.default.clone())
}

fn selector_key(selector: &blockscope_entity::TextureSelector, value: &NbtValue) -> Option<String> {
    if let Some(mask) = selector.mask {
        let value = integer_value(value)? as u64;
        return Some(((value & mask) >> selector.shift).to_string());
    }
    scalar_key(value)
}

fn integer_value(value: &NbtValue) -> Option<i64> {
    match value {
        NbtValue::Byte(value) => Some(i64::from(*value)),
        NbtValue::Short(value) => Some(i64::from(*value)),
        NbtValue::Int(value) => Some(i64::from(*value)),
        NbtValue::Long(value) => Some(*value),
        _ => None,
    }
}

fn scalar_key(value: &NbtValue) -> Option<String> {
    match value {
        NbtValue::String(value) => Some(value.clone()),
        NbtValue::Byte(value) => Some(value.to_string()),
        NbtValue::Short(value) => Some(value.to_string()),
        NbtValue::Int(value) => Some(value.to_string()),
        NbtValue::Long(value) => Some(value.to_string()),
        _ => None,
    }
}

/// Accept both `minecraft:tabby` and `tabby` keys. Entity data has used both
/// forms across versions and registry generations.
fn selector_case<'a>(
    cases: &'a std::collections::BTreeMap<String, String>,
    key: &str,
) -> Option<&'a String> {
    cases
        .get(key)
        .or_else(|| cases.get(strip_namespace(key)))
        .or_else(|| {
            let namespaced = format!("minecraft:{key}");
            cases.get(namespaced.as_str())
        })
}

pub fn key_for(resolved: &ResolvedEntity, entity: &Entity, data_version: i32) -> EntityMaterialKey {
    let model_id = match &resolved.model {
        ResolvedModel::Parts { family } => family.id.clone(),
        _ => String::new(),
    };
    let selection = match &resolved.variant.model {
        VariantModel::Parts(parts) => {
            let mut selection = String::new();
            for path in selected_texture_paths(parts, entity) {
                selection.push_str(path.as_deref().unwrap_or("-"));
                selection.push('|');
            }
            selection.push(';');
            for index in 0..parts.textures.len() {
                let tint = parts
                    .texture_tints
                    .get(index)
                    .and_then(|tint| tint.as_ref())
                    .or(parts.tint.as_ref());
                let (color, _) = resolve_tint(tint, &entity.data);
                let _ = write!(
                    selection,
                    "{:02x}{:02x}{:02x}{:02x};",
                    color.r, color.g, color.b, color.a
                );
            }
            if let Some(ticks) = dragon_render_state(entity, data_version)
                .and_then(|state| state.death_ticks)
                .filter(|&ticks| ticks > 0)
            {
                let _ = write!(selection, "DragonDeathTime={ticks};");
            }
            selection
        }
        VariantModel::Painting(painting) => {
            let motive = selected_motive(painting, entity).0;
            let texture = painting
                .motives
                .get(motive)
                .or_else(|| painting.motives.get(&painting.default_motive))
                .map(|size| size.texture.as_str())
                .unwrap_or_default();
            format!("{motive}|{texture}")
        }
        VariantModel::Billboard(billboard) => {
            let (color, _) = resolve_tint(billboard.tint.as_ref(), &entity.data);
            format!(
                "{}|{:02x}{:02x}{:02x}{:02x}",
                billboard.texture, color.r, color.g, color.b, color.a
            )
        }
        VariantModel::Block(_)
        | VariantModel::Item(_)
        | VariantModel::Display(_)
        | VariantModel::Special(_) => String::new(),
    };

    EntityMaterialKey {
        entity_id: resolved.entity_type.id.clone(),
        variant_id: resolved.variant.id.clone(),
        model_id,
        selection,
        data_version,
        known: resolved.known,
    }
}

fn selected_motive<'a>(painting: &'a PaintingVariant, entity: &'a Entity) -> (&'a str, bool) {
    let motive = painting
        .motive
        .get(&entity.data)
        .and_then(|value| match value {
            NbtValue::String(value) => Some(strip_namespace(value)),
            _ => None,
        });
    match motive {
        Some(motive) if painting.motives.contains_key(motive) => (motive, true),
        _ => (painting.default_motive.as_str(), false),
    }
}
