use crate::attachment::Attachment;
use crate::coverage::{CoverageGap, CoverageReport};
use crate::entity_type::{
    EntityCategory, EntityDimensions, EntityType, EntityTypeFile, EntityVariant, VersionRange,
};
use crate::error::{EntityCatalogError, EntityCatalogErrorCode};
use crate::model::{ModelBox, ModelFamily, ModelPart};
use crate::pose::PoseRules;
use crate::predicate::Predicate;
use crate::resolve::{ResolvedEntity, ResolvedModel, resolve_pose};
use crate::state::resolve_state;
use crate::variant::{
    BillboardVariant, BlockVariant, DisplayVariant, ItemVariant, PaintingVariant, PartsVariant,
    SpecialVariant, Tint, VariantModel,
};
use blockscope_mesh::Rgba;
use blockscope_scene::Entity;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

const SCHEMA_VERSION: u32 = 1;

const VERSIONS_JSON: &str = include_str!("../data/versions.json");
const TEXTURE_ALIASES_JSON: &str = include_str!("../data/texture_aliases.json");
const ENTITY_FILES: &[&str] = &[
    include_str!("../data/entities/humanoid/zombie.json"),
    include_str!("../data/entities/humanoid/skeleton.json"),
    include_str!("../data/entities/humanoid/villager.json"),
    include_str!("../data/entities/humanoid/illager.json"),
    include_str!("../data/entities/humanoid/piglin.json"),
    include_str!("../data/entities/animal.json"),
    include_str!("../data/entities/animal_companions.json"),
    include_str!("../data/entities/monster.json"),
    include_str!("../data/entities/phantom.json"),
    include_str!("../data/entities/misc.json"),
    include_str!("../data/entities/misc/paintings.json"),
    include_str!("../data/entities/vehicles.json"),
    include_str!("../data/entities/projectiles.json"),
    include_str!("../data/entities/misc_extras.json"),
    include_str!("../data/entities/animal_small.json"),
    include_str!("../data/entities/animal_aquatic.json"),
    include_str!("../data/entities/animal_land_mammals.json"),
    include_str!("../data/entities/new26.json"),
    include_str!("../data/entities/legacy/animal_fish.json"),
    include_str!("../data/entities/legacy/animal_aquatic.json"),
    include_str!("../data/entities/legacy/animal_small.json"),
    include_str!("../data/entities/legacy/animal_land.json"),
    include_str!("../data/entities/legacy/animal_companions.json"),
    include_str!("../data/entities/legacy/animal_farm.json"),
    include_str!("../data/entities/legacy/animal_mounts.json"),
    include_str!("../data/entities/legacy/misc.json"),
    include_str!("../data/entities/legacy/late_animal_farm.json"),
    include_str!("../data/entities/legacy/late_animal_land.json"),
    include_str!("../data/entities/legacy/late_animal_companions.json"),
    include_str!("../data/entities/legacy/late_animal_aquatic.json"),
    include_str!("../data/entities/legacy/late_misc.json"),
];
const MODEL_FILES: &[&str] = &[
    include_str!("../data/models/humanoid.json"),
    include_str!("../data/models/humanoid/humanoid.json"),
    include_str!("../data/models/humanoid/skeleton.json"),
    include_str!("../data/models/humanoid/zombie.json"),
    include_str!("../data/models/humanoid/villager.json"),
    include_str!("../data/models/humanoid/illager.json"),
    include_str!("../data/models/humanoid/piglin.json"),
    include_str!("../data/models/humanoid/mannequin.json"),
    include_str!("../data/models/animal/cow.json"),
    include_str!("../data/models/animal/pig.json"),
    include_str!("../data/models/animal/chicken.json"),
    include_str!("../data/models/animal/sheep.json"),
    include_str!("../data/models/animal/horse.json"),
    include_str!("../data/models/animal/rabbit.json"),
    include_str!("../data/models/animal/wolf.json"),
    include_str!("../data/models/animal/cat.json"),
    include_str!("../data/models/animal/fox.json"),
    include_str!("../data/models/animal/small_bat.json"),
    include_str!("../data/models/animal/small_bee.json"),
    include_str!("../data/models/animal/small_frog.json"),
    include_str!("../data/models/animal/small_parrot.json"),
    include_str!("../data/models/animal/aquatic_axolotl.json"),
    include_str!("../data/models/animal/aquatic_dolphin.json"),
    include_str!("../data/models/animal/aquatic_squid.json"),
    include_str!("../data/models/animal/aquatic_fish.json"),
    include_str!("../data/models/animal/aquatic_tropical_fish.json"),
    include_str!("../data/models/animal/aquatic_tadpole.json"),
    include_str!("../data/models/animal/aquatic_turtle.json"),
    include_str!("../data/models/animal/land_mammals_armadillo_goat.json"),
    include_str!("../data/models/animal/land_mammals_camel_mooshroom.json"),
    include_str!("../data/models/animal/land_mammals_donkey_mule.json"),
    include_str!("../data/models/animal/land_mammals_felines_bears.json"),
    include_str!("../data/models/animal/land_mammals_llamas.json"),
    include_str!("../data/models/animal/land_mammals_sniffer_strider.json"),
    include_str!("../data/models/animal/land_mammals_undead_horses.json"),
    include_str!("../data/models/animal/new26_camel_husk.json"),
    include_str!("../data/models/animal/new26_copper_golem.json"),
    include_str!("../data/models/animal/new26_happy_ghast.json"),
    include_str!("../data/models/animal/new26_happy_ghast_baby.json"),
    include_str!("../data/models/animal/new26_nautilus.json"),
    include_str!("../data/models/monster/new26_sulfur_cube.json"),
    include_str!("../data/models/monster/new26_zombie_nautilus.json"),
    include_str!("../data/models/monster/new26_zombie_nautilus_coral.json"),
    include_str!("../data/models/monster/creeper.json"),
    include_str!("../data/models/monster/spider.json"),
    include_str!("../data/models/monster/enderman.json"),
    include_str!("../data/models/monster/slime.json"),
    include_str!("../data/models/monster/ghast.json"),
    include_str!("../data/models/monster/elder_guardian.json"),
    include_str!("../data/models/monster/breeze.json"),
    include_str!("../data/models/monster/magma_cube.json"),
    include_str!("../data/models/monster/blaze.json"),
    include_str!("../data/models/monster/shulker.json"),
    include_str!("../data/models/monster/iron_golem.json"),
    include_str!("../data/models/monster/guardian.json"),
    include_str!("../data/models/monster/ravager.json"),
    include_str!("../data/models/monster/wither.json"),
    include_str!("../data/models/monster/snow_golem.json"),
    include_str!("../data/models/monster/silverfish.json"),
    include_str!("../data/models/monster/phantom.json"),
    include_str!("../data/models/monster/endermite.json"),
    include_str!("../data/models/monster/hoglin.json"),
    include_str!("../data/models/monster/zoglin.json"),
    include_str!("../data/models/monster/vex.json"),
    include_str!("../data/models/monster/allay.json"),
    include_str!("../data/models/monster/creaking.json"),
    include_str!("../data/models/monster/ender_dragon.json"),
    include_str!("../data/models/monster/warden.json"),
    include_str!("../data/models/misc/boats.json"),
    include_str!("../data/models/misc/armor_stand.json"),
    include_str!("../data/models/misc/leash_knot.json"),
    include_str!("../data/models/misc/projectiles.json"),
    include_str!("../data/models/misc/extras_crystal.json"),
    include_str!("../data/models/misc/extras_projectiles.json"),
    include_str!("../data/models/misc/minecarts.json"),
    include_str!("../data/models/misc.json"),
    include_str!("../data/models/legacy_1_20/animal_small.json"),
    include_str!("../data/models/legacy_1_20/animal_land.json"),
    include_str!("../data/models/legacy_1_20/baby_farm.json"),
    include_str!("../data/models/legacy_1_20/baby_companions.json"),
    include_str!("../data/models/legacy_1_20/baby_land.json"),
    include_str!("../data/models/legacy_1_20/baby_humanoid.json"),
    include_str!("../data/models/legacy_1_20/monster_legacy.json"),
    include_str!("../data/models/legacy_1_20/animal_babies.json"),
    include_str!("../data/models/legacy_1_20/companion_babies.json"),
    include_str!("../data/models/legacy_1_20/sheep_legacy.json"),
    include_str!("../data/models/legacy_1_20/horse_legacy.json"),
    include_str!("../data/models/legacy_1_20/mount_babies_legacy.json"),
    include_str!("../data/models/legacy_1_20/undead_horse_legacy.json"),
    include_str!("../data/models/legacy_1_20/llama_legacy.json"),
    include_str!("../data/models/legacy_1_20/vehicle_legacy.json"),
    include_str!("../data/models/legacy_1_21_11.json"),
];

static BUILTIN: OnceLock<Result<EntityCatalog, EntityCatalogError>> = OnceLock::new();

#[derive(Debug, Clone)]
pub struct EntityCatalog {
    pub(crate) entity_types: BTreeMap<String, Vec<Arc<EntityType>>>,
    pub(crate) families: BTreeMap<String, Arc<ModelFamily>>,
    pub(crate) texture_aliases: Vec<TextureAliasGroup>,
    pub(crate) versions: Vec<(String, i32)>,
    pub(crate) fallback: Arc<EntityType>,
    pub(crate) fallback_family: Arc<ModelFamily>,
}

impl EntityCatalog {
    pub fn builtin() -> Result<&'static Self, EntityCatalogError> {
        BUILTIN
            .get_or_init(|| Self::from_json(VERSIONS_JSON, ENTITY_FILES, MODEL_FILES))
            .as_ref()
            .map_err(Clone::clone)
    }

    pub fn from_json(
        versions_json: &str,
        entity_json: &[&str],
        model_json: &[&str],
    ) -> Result<Self, EntityCatalogError> {
        let versions: VersionsFile = parse_json(versions_json, "versions")?;
        check_schema(versions.schema_version, "versions")?;
        let versions = versions
            .versions
            .into_iter()
            .map(|entry| (entry.label, entry.data_version))
            .collect::<Vec<_>>();
        let aliases: TextureAliasFile = parse_json(TEXTURE_ALIASES_JSON, "texture aliases")?;
        check_schema(aliases.schema_version, "texture aliases")?;
        for group in &aliases.groups {
            if group.versions.min > group.versions.max.unwrap_or(i32::MAX) {
                return Err(EntityCatalogError::new(
                    EntityCatalogErrorCode::InvalidVersionRange,
                    "texture alias group has an inverted version range",
                ));
            }
            if group
                .paths
                .iter()
                .any(|(from, to)| from.is_empty() || to.is_empty())
            {
                return Err(EntityCatalogError::new(
                    EntityCatalogErrorCode::InvalidModel,
                    "texture alias paths must not be empty",
                ));
            }
        }

        let mut labels = BTreeSet::new();
        let mut data_versions = BTreeSet::new();
        for (label, data_version) in &versions {
            if label.is_empty()
                || !labels.insert(label.clone())
                || *data_version <= 0
                || !data_versions.insert(*data_version)
            {
                return Err(EntityCatalogError::new(
                    EntityCatalogErrorCode::InvalidVersionRange,
                    format!("invalid or duplicate version entry '{label}' ({data_version})"),
                ));
            }
        }

        let mut families = BTreeMap::new();
        for (index, file) in model_json.iter().enumerate() {
            let file: ModelFile = parse_json(file, &format!("model file {index}"))?;
            check_schema(file.schema_version, &format!("model file {index}"))?;
            for family in file.families {
                let id = family.id.clone();
                validate_family(&family)?;
                if families.insert(id.clone(), Arc::new(family)).is_some() {
                    return Err(EntityCatalogError::new(
                        EntityCatalogErrorCode::DuplicateModelFamily,
                        format!("model family '{id}' appears more than once"),
                    ));
                }
            }
        }

        let mut entity_types: BTreeMap<String, Vec<Arc<EntityType>>> = BTreeMap::new();
        for (index, file) in entity_json.iter().enumerate() {
            let file: EntityFile = parse_json(file, &format!("entity file {index}"))?;
            check_schema(file.schema_version, &format!("entity file {index}"))?;
            for entity in file.entities {
                let entity = to_entity_type(entity);
                validate_entity_type(&entity, &families)?;
                entity_types
                    .entry(entity.id.clone())
                    .or_default()
                    .push(Arc::new(entity));
            }
        }

        for (id, entries) in &mut entity_types {
            entries.sort_by_key(|entry| entry.versions.min);
            for pair in entries.windows(2) {
                if pair[0].versions.overlaps(&pair[1].versions) {
                    return Err(EntityCatalogError::new(
                        EntityCatalogErrorCode::OverlappingVersionRange,
                        format!("entity '{id}' has overlapping version ranges"),
                    ));
                }
            }
        }

        let (fallback, fallback_family) = fallback_entity();

        Ok(Self {
            entity_types,
            families,
            texture_aliases: aliases.groups,
            versions,
            fallback,
            fallback_family,
        })
    }

    /// Resolve a virtual texture path to the asset path used by a version.
    pub fn texture_path<'a>(&'a self, path: &'a str, data_version: i32) -> &'a str {
        self.texture_aliases
            .iter()
            .filter(|group| group.versions.contains(data_version))
            .find_map(|group| group.paths.get(path))
            .map(String::as_str)
            .unwrap_or(path)
    }

    pub fn resolve(&self, entity: &Entity, data_version: i32) -> ResolvedEntity {
        let Some(candidates) = self.entity_types.get(&entity.id) else {
            return self.resolve_fallback(entity);
        };

        let (entity_type, version_fallback) = self.select_version(candidates, data_version);
        let (mut variant, variant_fallback) = self.select_variant(&entity_type, entity);

        let parts = match &variant.model {
            VariantModel::Parts(parts) => Some(parts),
            _ => None,
        };
        let family = parts.and_then(|parts| self.families.get(&parts.family).cloned());
        let model_fallback = parts.is_some() && family.is_none();
        let mut family = family.unwrap_or_else(|| self.fallback_family.clone());
        let pose_rules = parts
            .and_then(|parts| parts.pose.as_ref())
            .unwrap_or(&family.pose);
        let default_scale = match &variant.model {
            VariantModel::Parts(parts) => parts.scale,
            _ => 1.0,
        };
        let mut pose = resolve_pose(entity, pose_rules, default_scale);
        let state = resolve_state(entity, data_version);
        if let crate::EntityState::Pillager(pillager) = &state {
            pillager.apply_pose(&mut pose);
        }
        crate::equipment::apply_hands(entity, &mut variant, &mut pose);
        crate::armor::apply_armor(entity, data_version, &mut variant, &mut family, &mut pose);
        crate::animal_state::apply(entity, data_version, &mut family, &mut variant, &mut pose);
        crate::monster_state::apply(entity, data_version, &mut family, &mut variant, &mut pose);
        crate::humanoid_state::apply(entity, data_version, &mut family, &mut variant, &mut pose);
        let dimensions = state.dimensions().unwrap_or(entity_type.dimensions);
        let code_paths = code_paths(entity);

        let model = match &variant.model {
            VariantModel::Parts(_) => ResolvedModel::Parts {
                family: family.clone(),
            },
            VariantModel::Block(_) => ResolvedModel::Block,
            VariantModel::Item(_) => ResolvedModel::Item,
            VariantModel::Painting(_) => ResolvedModel::Painting,
            VariantModel::Billboard(_) => ResolvedModel::Billboard,
            VariantModel::Display(_) => ResolvedModel::Display,
            VariantModel::Special(_) => ResolvedModel::Special,
        };

        ResolvedEntity {
            entity_type: entity_type.clone(),
            variant,
            model,
            pose,
            state,
            dimensions,
            known: true,
            version_fallback,
            variant_fallback: variant_fallback || model_fallback,
            code_paths,
        }
    }

    pub fn entity_types(&self) -> impl Iterator<Item = &EntityType> {
        self.entity_types
            .values()
            .flat_map(|entries| entries.iter().map(Arc::as_ref))
    }

    pub fn families(&self) -> impl Iterator<Item = &ModelFamily> {
        self.families.values().map(Arc::as_ref)
    }

    pub fn versions(&self) -> &[(String, i32)] {
        &self.versions
    }

    pub fn coverage(&self) -> CoverageReport {
        self.coverage_with_handlers(&BTreeSet::new())
    }

    pub fn coverage_with_handlers(&self, handlers: &BTreeSet<String>) -> CoverageReport {
        let mut report = CoverageReport::default();

        for entries in self.entity_types.values() {
            for entity_type in entries {
                report.entity_count += 1;
                *report.by_category.entry(entity_type.category).or_default() += 1;
                let mut entity_reviewed = true;
                for variant in &entity_type.variants {
                    report.variant_count += 1;
                    if variant.reviewed {
                        report.reviewed_variants += 1;
                    } else {
                        entity_reviewed = false;
                        report.unreviewed.push(CoverageGap {
                            entity_id: entity_type.id.clone(),
                            variant_id: Some(variant.id.clone()),
                            kind: variant.model.kind().to_string(),
                            source_version: variant.source_version.clone(),
                        });
                    }
                    if let VariantModel::Special(special) = &variant.model {
                        report.special_handlers.insert(special.handler.clone());
                    }
                }
                if entity_reviewed {
                    report.reviewed_entities += 1;
                }
            }
        }

        for family in self.families.values() {
            report.family_count += 1;
            if family.reviewed {
                report.reviewed_families += 1;
            } else {
                report.unreviewed.push(CoverageGap {
                    entity_id: family.id.clone(),
                    variant_id: None,
                    kind: "modelFamily".to_string(),
                    source_version: family.source_version.clone(),
                });
            }
        }

        report.missing_handlers = report
            .special_handlers
            .iter()
            .filter(|handler| !handlers.contains(*handler))
            .cloned()
            .collect();

        report.unreviewed.sort_by(|left, right| {
            left.entity_id
                .cmp(&right.entity_id)
                .then(left.variant_id.cmp(&right.variant_id))
                .then(left.source_version.cmp(&right.source_version))
        });

        report
    }

    fn select_version(
        &self,
        candidates: &[Arc<EntityType>],
        data_version: i32,
    ) -> (Arc<EntityType>, bool) {
        if let Some(entry) = candidates
            .iter()
            .filter(|entry| entry.versions.contains(data_version))
            .max_by_key(|entry| entry.versions.min)
        {
            return (entry.clone(), false);
        }

        let fallback = candidates
            .iter()
            .filter(|entry| entry.versions.min <= data_version)
            .max_by_key(|entry| entry.versions.min)
            .or_else(|| candidates.iter().min_by_key(|entry| entry.versions.min))
            .cloned()
            .unwrap_or_else(|| self.fallback.clone());
        (fallback, true)
    }

    fn select_variant(
        &self,
        entity_type: &EntityType,
        entity: &Entity,
    ) -> (Arc<EntityVariant>, bool) {
        if let Some(variant) = entity_type.variants.iter().find(|variant| {
            variant
                .when
                .as_ref()
                .is_none_or(|predicate| predicate.evaluate(entity))
        }) {
            return (variant.clone(), false);
        }

        let fallback = entity_type
            .variants
            .iter()
            .find(|variant| variant.id == entity_type.default_variant)
            .or_else(|| entity_type.variants.first())
            .cloned()
            .unwrap_or_else(|| self.fallback.variants[0].clone());
        (fallback, true)
    }

    fn resolve_fallback(&self, entity: &Entity) -> ResolvedEntity {
        let variant = self.fallback.variants[0].clone();
        let pose = resolve_pose(entity, &self.fallback_family.pose, 1.0);
        ResolvedEntity {
            entity_type: self.fallback.clone(),
            variant,
            model: ResolvedModel::Parts {
                family: self.fallback_family.clone(),
            },
            pose,
            state: crate::state::EntityState::Default,
            dimensions: self.fallback.dimensions,
            known: false,
            version_fallback: false,
            variant_fallback: false,
            code_paths: BTreeSet::new(),
        }
    }
}

/// Top-level NBT keys read by the code-driven state modules.
fn code_paths(entity: &Entity) -> BTreeSet<&'static str> {
    let mut paths = BTreeSet::new();
    for source in [
        crate::equipment::consumed_paths(entity),
        crate::armor::consumed_paths(entity),
        crate::animal_state::consumed_paths(entity),
        crate::monster_state::consumed_paths(entity),
        crate::humanoid_state::consumed_paths(entity),
    ] {
        paths.extend(source.iter().copied());
    }
    paths
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct VersionsFile {
    schema_version: u32,
    versions: Vec<VersionEntry>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct VersionEntry {
    label: String,
    data_version: i32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct TextureAliasFile {
    schema_version: u32,
    groups: Vec<TextureAliasGroup>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct TextureAliasGroup {
    versions: VersionRange,
    paths: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct EntityFile {
    schema_version: u32,
    entities: Vec<EntityTypeFile>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ModelFile {
    schema_version: u32,
    families: Vec<ModelFamily>,
}

fn parse_json<T: for<'de> Deserialize<'de>>(
    json: &str,
    label: &str,
) -> Result<T, EntityCatalogError> {
    serde_json::from_str(json).map_err(|error| {
        EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidJson,
            format!("{label}: {error}"),
        )
    })
}

fn check_schema(version: u32, label: &str) -> Result<(), EntityCatalogError> {
    if version == SCHEMA_VERSION {
        Ok(())
    } else {
        Err(EntityCatalogError::new(
            EntityCatalogErrorCode::UnsupportedSchemaVersion,
            format!("{label} uses schema version {version}, expected {SCHEMA_VERSION}"),
        ))
    }
}

fn to_entity_type(file: EntityTypeFile) -> EntityType {
    EntityType {
        id: file.id,
        versions: file.versions,
        category: file.category,
        dimensions: file.dimensions,
        default_variant: file.default_variant,
        variants: file.variants.into_iter().map(Arc::new).collect(),
    }
}

fn validate_entity_type(
    entity_type: &EntityType,
    families: &BTreeMap<String, Arc<ModelFamily>>,
) -> Result<(), EntityCatalogError> {
    if entity_type.id.is_empty() {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            "entity id must not be empty",
        ));
    }
    if entity_type.versions.min > entity_type.versions.max.unwrap_or(i32::MAX) {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidVersionRange,
            format!("entity '{}' has an inverted version range", entity_type.id),
        ));
    }
    if !entity_type.dimensions.width.is_finite()
        || !entity_type.dimensions.height.is_finite()
        || entity_type.dimensions.width < 0.0
        || entity_type.dimensions.height < 0.0
    {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!("entity '{}' has invalid dimensions", entity_type.id),
        ));
    }
    if entity_type.variants.is_empty() {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!("entity '{}' has no variants", entity_type.id),
        ));
    }

    let mut variant_ids = BTreeSet::new();
    let mut default_seen = false;
    for variant in &entity_type.variants {
        if !variant_ids.insert(variant.id.as_str()) {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::DuplicateVariant,
                format!(
                    "entity '{}' has duplicate variant '{}'",
                    entity_type.id, variant.id
                ),
            ));
        }
        if variant.id == entity_type.default_variant {
            if variant.when.is_some() {
                return Err(EntityCatalogError::new(
                    EntityCatalogErrorCode::UnknownDefaultVariant,
                    format!(
                        "entity '{}' default variant '{}' must not have a predicate",
                        entity_type.id, variant.id
                    ),
                ));
            }
            default_seen = true;
        }
        if variant.source_version.is_empty() {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidModel,
                format!(
                    "entity '{}' variant '{}' has no source version",
                    entity_type.id, variant.id
                ),
            ));
        }
        if let Some(predicate) = &variant.when {
            validate_predicate(predicate).map_err(|message| {
                EntityCatalogError::new(
                    EntityCatalogErrorCode::InvalidPredicate,
                    format!(
                        "entity '{}' variant '{}': {message}",
                        entity_type.id, variant.id
                    ),
                )
            })?;
        }
        validate_variant(entity_type, variant, families)?;
    }

    if !default_seen {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::UnknownDefaultVariant,
            format!(
                "entity '{}' default variant '{}' does not exist",
                entity_type.id, entity_type.default_variant
            ),
        ));
    }

    let default_index = entity_type
        .variants
        .iter()
        .position(|variant| variant.id == entity_type.default_variant)
        .expect("default_seen guarantees a default variant");
    if default_index + 1 != entity_type.variants.len() {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "entity '{}' default variant '{}' must be the last variant",
                entity_type.id, entity_type.default_variant
            ),
        ));
    }
    if entity_type
        .variants
        .iter()
        .any(|variant| variant.id != entity_type.default_variant && variant.when.is_none())
    {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "entity '{}' has a non-default variant without a predicate",
                entity_type.id
            ),
        ));
    }

    Ok(())
}

fn validate_variant(
    entity_type: &EntityType,
    variant: &EntityVariant,
    families: &BTreeMap<String, Arc<ModelFamily>>,
) -> Result<(), EntityCatalogError> {
    match &variant.model {
        VariantModel::Parts(parts) => validate_parts_variant(entity_type, variant, parts, families),
        VariantModel::Block(block) => validate_block_variant(entity_type, variant, block),
        VariantModel::Item(item) => validate_item_variant(entity_type, variant, item),
        VariantModel::Painting(painting) => {
            validate_painting_variant(entity_type, variant, painting)
        }
        VariantModel::Billboard(billboard) => {
            validate_billboard_variant(entity_type, variant, billboard)
        }
        VariantModel::Display(display) => validate_display_variant(entity_type, variant, display),
        VariantModel::Special(special) => validate_special_variant(entity_type, variant, special),
    }
}

fn validate_parts_variant(
    entity_type: &EntityType,
    variant: &EntityVariant,
    parts: &PartsVariant,
    families: &BTreeMap<String, Arc<ModelFamily>>,
) -> Result<(), EntityCatalogError> {
    let family = families.get(&parts.family).ok_or_else(|| {
        EntityCatalogError::new(
            EntityCatalogErrorCode::UnknownModelFamily,
            format!(
                "entity '{}' variant '{}' references unknown family '{}'",
                entity_type.id, variant.id, parts.family
            ),
        )
    })?;

    if parts.textures.iter().any(String::is_empty) {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "entity '{}' variant '{}' has an empty texture path",
                entity_type.id, variant.id
            ),
        ));
    }
    // Geometry-free families (markers and other invisible entities) have no
    // texture slots. A textured family must still declare its textures.
    if parts.textures.is_empty() && family_has_geometry(family) {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "entity '{}' variant '{}' needs at least one texture",
                entity_type.id, variant.id
            ),
        ));
    }
    if parts.texture_tints.len() > parts.textures.len() {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "entity '{}' variant '{}' has more texture tints than textures",
                entity_type.id, variant.id
            ),
        ));
    }
    validate_texture_selectors(parts, entity_type, variant)?;
    for overlay in &parts.texture_overlays {
        if overlay.texture >= parts.textures.len() {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidTextureIndex,
                format!(
                    "entity '{}' variant '{}' overlay texture {} exceeds {} textures",
                    entity_type.id,
                    variant.id,
                    overlay.texture,
                    parts.textures.len()
                ),
            ));
        }
    }
    if let Some(tint) = &parts.tint {
        validate_tint(tint, entity_type, variant)?;
    }
    for tint in parts.texture_tints.iter().flatten() {
        validate_tint(tint, entity_type, variant)?;
    }
    if !parts.scale.is_finite() || parts.scale <= 0.0 {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "entity '{}' variant '{}' has invalid scale",
                entity_type.id, variant.id
            ),
        ));
    }

    let part_names = family.all_part_names();
    if let Some(pose) = &parts.pose {
        validate_pose(pose, &part_names, entity_type, variant)?;
    }
    validate_composed_scale(parts.pose.as_ref().unwrap_or(&family.pose), parts.scale)?;
    for attachment in &parts.attachments {
        validate_attachment(attachment, &part_names, entity_type, variant)?;
    }
    for part in &family.parts {
        validate_part_textures(part, parts.textures.len(), entity_type, variant)?;
    }

    Ok(())
}

fn validate_texture_selectors(
    parts: &PartsVariant,
    entity_type: &EntityType,
    variant: &EntityVariant,
) -> Result<(), EntityCatalogError> {
    let mut slots = BTreeSet::new();
    for selector in &parts.texture_selectors {
        if selector.slot >= parts.textures.len() {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidTextureIndex,
                format!(
                    "entity '{}' variant '{}' selector slot {} exceeds {} textures",
                    entity_type.id,
                    variant.id,
                    selector.slot,
                    parts.textures.len()
                ),
            ));
        }
        if !slots.insert(selector.slot) {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidModel,
                format!(
                    "entity '{}' variant '{}' has duplicate selector for texture slot {}",
                    entity_type.id, variant.id, selector.slot
                ),
            ));
        }
        if selector.shift >= 64 || selector.mask == Some(0) {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidModel,
                format!(
                    "entity '{}' variant '{}' selector for slot {} has an invalid mask or shift",
                    entity_type.id, variant.id, selector.slot
                ),
            ));
        }
        if selector.cases.is_empty() && selector.default.is_none() {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidModel,
                format!(
                    "entity '{}' variant '{}' selector for slot {} has no cases or default",
                    entity_type.id, variant.id, selector.slot
                ),
            ));
        }
        for (key, path) in &selector.cases {
            if key.is_empty() || path.is_empty() {
                return Err(EntityCatalogError::new(
                    EntityCatalogErrorCode::InvalidModel,
                    format!(
                        "entity '{}' variant '{}' selector for slot {} has an empty case",
                        entity_type.id, variant.id, selector.slot
                    ),
                ));
            }
        }
        if selector.default.as_ref().is_some_and(String::is_empty) {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidModel,
                format!(
                    "entity '{}' variant '{}' selector for slot {} has an empty default",
                    entity_type.id, variant.id, selector.slot
                ),
            ));
        }
    }
    Ok(())
}

fn validate_tint(
    tint: &Tint,
    entity_type: &EntityType,
    variant: &EntityVariant,
) -> Result<(), EntityCatalogError> {
    if matches!(tint, Tint::PackedDye { shift, .. } if *shift >= 64) {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "entity '{}' variant '{}' has an invalid packed dye shift",
                entity_type.id, variant.id
            ),
        ));
    }
    if let Tint::Fixed { color } = tint
        && Rgba::from_hex(color).is_err()
    {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "entity '{}' variant '{}' has an invalid fixed tint '{}'",
                entity_type.id, variant.id, color
            ),
        ));
    }
    Ok(())
}

fn validate_block_variant(
    entity_type: &EntityType,
    variant: &EntityVariant,
    block: &BlockVariant,
) -> Result<(), EntityCatalogError> {
    if !block.transform.is_finite() {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "entity '{}' variant '{}' has an invalid block transform",
                entity_type.id, variant.id
            ),
        ));
    }
    if block
        .default_state
        .as_ref()
        .is_some_and(|state| state.trim().is_empty())
    {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "entity '{}' variant '{}' has an empty default block state",
                entity_type.id, variant.id
            ),
        ));
    }
    Ok(())
}

fn validate_item_variant(
    entity_type: &EntityType,
    variant: &EntityVariant,
    item: &ItemVariant,
) -> Result<(), EntityCatalogError> {
    if !item.transform.is_finite() {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "entity '{}' variant '{}' has an invalid item transform",
                entity_type.id, variant.id
            ),
        ));
    }
    Ok(())
}

fn validate_painting_variant(
    entity_type: &EntityType,
    variant: &EntityVariant,
    painting: &PaintingVariant,
) -> Result<(), EntityCatalogError> {
    if painting.motives.is_empty() || !painting.motives.contains_key(&painting.default_motive) {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "entity '{}' variant '{}' has no valid default painting motive",
                entity_type.id, variant.id
            ),
        ));
    }
    for (motive, size) in &painting.motives {
        if size.texture.is_empty() || size.width == 0 || size.height == 0 {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidModel,
                format!(
                    "entity '{}' variant '{}' motive '{}' is invalid",
                    entity_type.id, variant.id, motive
                ),
            ));
        }
    }
    Ok(())
}

fn validate_billboard_variant(
    entity_type: &EntityType,
    variant: &EntityVariant,
    billboard: &BillboardVariant,
) -> Result<(), EntityCatalogError> {
    if billboard.texture.is_empty()
        || !billboard.size[0].is_finite()
        || !billboard.size[1].is_finite()
        || billboard.size[0] <= 0.0
        || billboard.size[1] <= 0.0
        || !billboard.offset.iter().all(|value| value.is_finite())
    {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "entity '{}' variant '{}' has an invalid billboard",
                entity_type.id, variant.id
            ),
        ));
    }
    if let Some(tint) = &billboard.tint {
        validate_tint(tint, entity_type, variant)?;
    }
    Ok(())
}

fn validate_display_variant(
    _entity_type: &EntityType,
    _variant: &EntityVariant,
    _display: &DisplayVariant,
) -> Result<(), EntityCatalogError> {
    Ok(())
}

fn validate_special_variant(
    entity_type: &EntityType,
    variant: &EntityVariant,
    special: &SpecialVariant,
) -> Result<(), EntityCatalogError> {
    if special.handler.is_empty() {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "entity '{}' variant '{}' has an empty special handler",
                entity_type.id, variant.id
            ),
        ));
    }
    Ok(())
}

fn validate_pose(
    pose: &PoseRules,
    part_names: &[&str],
    entity_type: &EntityType,
    variant: &EntityVariant,
) -> Result<(), EntityCatalogError> {
    let contains = |name: &str| part_names.contains(&name);
    for part in &pose.hidden_parts {
        if !contains(part) {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPose,
                format!(
                    "entity '{}' variant '{}' hidden part '{}' does not exist",
                    entity_type.id, variant.id, part
                ),
            ));
        }
    }
    if let Some(head) = &pose.head_part
        && !contains(head)
    {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidPose,
            format!(
                "entity '{}' variant '{}' head part '{}' does not exist",
                entity_type.id, variant.id, head
            ),
        ));
    }
    for (part, rotation) in &pose.fixed_rotations {
        if !contains(part) {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPose,
                format!(
                    "entity '{}' variant '{}' fixed pose part '{}' does not exist",
                    entity_type.id, variant.id, part
                ),
            ));
        }
        if !rotation.iter().all(|value| value.is_finite()) {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPose,
                format!(
                    "entity '{}' variant '{}' fixed pose part '{}' has a non-finite rotation",
                    entity_type.id, variant.id, part
                ),
            ));
        }
    }
    for binding in &pose.part_bindings {
        if !contains(&binding.part) {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPose,
                format!(
                    "entity '{}' variant '{}' pose part '{}' does not exist",
                    entity_type.id, variant.id, binding.part
                ),
            ));
        }
        if !binding.default.iter().all(|value| value.is_finite()) {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPose,
                format!(
                    "entity '{}' variant '{}' pose part '{}' has a non-finite default",
                    entity_type.id, variant.id, binding.part
                ),
            ));
        }
    }
    for binding in &pose.visibility_bindings {
        if !contains(&binding.part) {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPose,
                format!(
                    "entity '{}' variant '{}' visibility part '{}' does not exist",
                    entity_type.id, variant.id, binding.part
                ),
            ));
        }
    }
    for binding in &pose.scale_bindings {
        if !binding.scale.is_finite() || binding.scale <= 0.0 {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPose,
                format!(
                    "entity '{}' variant '{}' has an invalid scale binding",
                    entity_type.id, variant.id
                ),
            ));
        }
    }
    validate_numeric_scales(pose)?;
    Ok(())
}

fn validate_composed_scale(pose: &PoseRules, base_scale: f32) -> Result<(), EntityCatalogError> {
    let mut range = [base_scale; 2];
    let conditional_ranges = pose
        .scale_bindings
        .iter()
        .map(|binding| [binding.scale.min(1.0), binding.scale.max(1.0)]);
    let numeric_ranges = pose.numeric_scale_bindings.iter().map(|binding| {
        let endpoints = binding
            .clamp
            .map(|value| value as f32 * binding.multiplier + binding.addend);
        [
            endpoints[0].min(endpoints[1]),
            endpoints[0].max(endpoints[1]),
        ]
    });
    // Include skipped conditional bindings, and check every intermediate f32 product.
    for factors in conditional_ranges.chain(numeric_ranges) {
        range = [range[0] * factors[0], range[1] * factors[1]];
        if range
            .iter()
            .any(|scale| !scale.is_finite() || *scale <= 0.0)
        {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPose,
                "composed scale must remain finite and positive for every binding",
            ));
        }
    }
    Ok(())
}

fn validate_numeric_scales(pose: &PoseRules) -> Result<(), EntityCatalogError> {
    for binding in &pose.numeric_scale_bindings {
        let valid = binding.clamp[0] <= binding.clamp[1]
            && binding.multiplier.is_finite()
            && binding.addend.is_finite()
            && binding.clamp.iter().all(|value| {
                let scale = *value as f32 * binding.multiplier + binding.addend;
                scale.is_finite() && scale > 0.0
            });
        if !valid {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPose,
                "numeric scale binding requires an ordered clamp and finite positive endpoint scales",
            ));
        }
    }
    Ok(())
}

fn validate_attachment(
    attachment: &Attachment,
    part_names: &[&str],
    entity_type: &EntityType,
    variant: &EntityVariant,
) -> Result<(), EntityCatalogError> {
    if let Some(part) = &attachment.part
        && !part_names.contains(&part.as_str())
    {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidAttachment,
            format!(
                "entity '{}' variant '{}' attachment part '{}' does not exist",
                entity_type.id, variant.id, part
            ),
        ));
    }
    if !attachment.transform.is_finite() {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidAttachment,
            format!(
                "entity '{}' variant '{}' has an invalid attachment transform",
                entity_type.id, variant.id
            ),
        ));
    }
    if let Some(predicate) = &attachment.when {
        validate_predicate(predicate).map_err(|message| {
            EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPredicate,
                format!(
                    "entity '{}' variant '{}': {message}",
                    entity_type.id, variant.id
                ),
            )
        })?;
    }
    let block_only = attachment.default_state.is_some() || attachment.display_offset.is_some();
    if block_only && attachment.kind != crate::attachment::AttachmentKind::Block {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidAttachment,
            format!(
                "entity '{}' variant '{}' uses block fields on a non-block attachment",
                entity_type.id, variant.id
            ),
        ));
    }
    if attachment
        .default_state
        .as_ref()
        .is_some_and(|state| state.trim().is_empty())
    {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidAttachment,
            format!(
                "entity '{}' variant '{}' has an empty default block state",
                entity_type.id, variant.id
            ),
        ));
    }
    Ok(())
}

fn family_has_geometry(family: &ModelFamily) -> bool {
    fn part_has_boxes(part: &ModelPart) -> bool {
        !part.boxes.is_empty() || part.children.iter().any(part_has_boxes)
    }
    family.parts.iter().any(part_has_boxes)
}

fn validate_part_textures(
    part: &ModelPart,
    texture_count: usize,
    entity_type: &EntityType,
    variant: &EntityVariant,
) -> Result<(), EntityCatalogError> {
    for model_box in &part.boxes {
        if model_box.texture >= texture_count {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidTextureIndex,
                format!(
                    "entity '{}' variant '{}' box texture {} exceeds {} textures",
                    entity_type.id, variant.id, model_box.texture, texture_count
                ),
            ));
        }
    }
    for child in &part.children {
        validate_part_textures(child, texture_count, entity_type, variant)?;
    }
    Ok(())
}

fn validate_family(family: &ModelFamily) -> Result<(), EntityCatalogError> {
    if family.id.is_empty() || family.source_version.is_empty() {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            "model family id and source version must not be empty",
        ));
    }
    if family.texture_size.contains(&0)
        || family.texture_sizes.values().any(|size| size.contains(&0))
    {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!("model family '{}' has a zero texture size", family.id),
        ));
    }
    if !family.translation.iter().all(|value| value.is_finite()) {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!("model family '{}' has a non-finite translation", family.id),
        ));
    }
    if family.parts.is_empty() {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!("model family '{}' has no parts", family.id),
        ));
    }

    let mut names = BTreeSet::new();
    for part in &family.parts {
        validate_part(part, &mut names, family)?;
    }
    if let Some(head) = &family.pose.head_part
        && !names.contains(head.as_str())
    {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidPose,
            format!(
                "model family '{}' head part '{}' does not exist",
                family.id, head
            ),
        ));
    }
    for part in &family.pose.hidden_parts {
        if !names.contains(part.as_str()) {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPose,
                format!(
                    "model family '{}' hidden part '{}' does not exist",
                    family.id, part
                ),
            ));
        }
    }
    for binding in &family.pose.part_bindings {
        if !names.contains(binding.part.as_str()) {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPose,
                format!(
                    "model family '{}' pose part '{}' does not exist",
                    family.id, binding.part
                ),
            ));
        }
        if !binding.default.iter().all(|value| value.is_finite()) {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPose,
                format!(
                    "model family '{}' pose part '{}' has a non-finite default",
                    family.id, binding.part
                ),
            ));
        }
    }
    for binding in &family.pose.visibility_bindings {
        if !names.contains(binding.part.as_str()) {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPose,
                format!(
                    "model family '{}' visibility part '{}' does not exist",
                    family.id, binding.part
                ),
            ));
        }
    }
    for binding in &family.pose.scale_bindings {
        if !binding.scale.is_finite() || binding.scale <= 0.0 {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPose,
                format!("model family '{}' has an invalid scale binding", family.id),
            ));
        }
    }
    validate_numeric_scales(&family.pose)?;
    Ok(())
}

fn validate_part(
    part: &ModelPart,
    names: &mut BTreeSet<String>,
    family: &ModelFamily,
) -> Result<(), EntityCatalogError> {
    if part.name.is_empty() || !names.insert(part.name.clone()) {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "model family '{}' has a duplicate or empty part name",
                family.id
            ),
        ));
    }
    if !part.pivot.iter().all(|value| value.is_finite())
        || !part.rotation.iter().all(|value| value.is_finite())
    {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "model family '{}' part '{}' has non-finite values",
                family.id, part.name
            ),
        ));
    }
    if part
        .scale
        .iter()
        .any(|value| !value.is_finite() || *value == 0.0)
    {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "model family '{}' part '{}' has invalid scale",
                family.id, part.name
            ),
        ));
    }
    if let Some(predicate) = &part.visible_when {
        validate_predicate(predicate).map_err(|message| {
            EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPredicate,
                format!(
                    "model family '{}' part '{}': {message}",
                    family.id, part.name
                ),
            )
        })?;
    }
    for model_box in &part.boxes {
        validate_box(model_box, family, &part.name)?;
    }
    for child in &part.children {
        validate_part(child, names, family)?;
    }
    Ok(())
}

fn validate_box(
    model_box: &ModelBox,
    family: &ModelFamily,
    part_name: &str,
) -> Result<(), EntityCatalogError> {
    if !model_box.from.iter().all(|value| value.is_finite())
        || !model_box.to.iter().all(|value| value.is_finite())
        || !model_box.uv.iter().all(|value| value.is_finite())
        || !model_box.inflate.is_finite()
    {
        return Err(EntityCatalogError::new(
            EntityCatalogErrorCode::InvalidModel,
            format!(
                "model family '{}' part '{}' has an invalid box",
                family.id, part_name
            ),
        ));
    }
    for axis in 0..3 {
        if model_box.from[axis] > model_box.to[axis] {
            return Err(EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidModel,
                format!(
                    "model family '{}' part '{}' has from > to on axis {axis}",
                    family.id, part_name
                ),
            ));
        }
    }
    if let Some(predicate) = &model_box.visible_when {
        validate_predicate(predicate).map_err(|message| {
            EntityCatalogError::new(
                EntityCatalogErrorCode::InvalidPredicate,
                format!(
                    "model family '{}' part '{}': {message}",
                    family.id, part_name
                ),
            )
        })?;
    }
    Ok(())
}

fn validate_predicate(predicate: &Predicate) -> Result<(), String> {
    predicate.validate()
}

fn fallback_entity() -> (Arc<EntityType>, Arc<ModelFamily>) {
    let family = Arc::new(ModelFamily {
        id: "fallback".to_string(),
        texture_size: [64, 64],
        texture_sizes: BTreeMap::new(),
        translation: [0.0, 0.0, 0.0],
        parts: vec![ModelPart {
            name: "body".to_string(),
            pivot: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0; 3],
            children: Vec::new(),
            boxes: vec![ModelBox {
                from: [3.0, 0.0, 3.0],
                to: [13.0, 29.0, 13.0],
                uv: [0.0, 0.0],
                texture: 0,
                inflate: 0.0,
                mirror: false,
                layer: None,
                visible_when: None,
            }],
            visible_when: None,
        }],
        pose: PoseRules::default(),
        reviewed: false,
        source_version: "fallback".to_string(),
        notes: Some("generic unknown-entity box".to_string()),
    });

    let variant = EntityVariant {
        id: "fallback".to_string(),
        when: None,
        model: VariantModel::Parts(Box::new(PartsVariant {
            family: "fallback".to_string(),
            textures: vec!["entity/unknown".to_string()],
            texture_selectors: Vec::new(),
            texture_overlays: Vec::new(),
            texture_tints: Vec::new(),
            tint: None,
            scale: 1.0,
            pose: None,
            attachments: Vec::new(),
        })),
        reviewed: false,
        source_version: "fallback".to_string(),
        notes: None,
    };

    let entity_type = Arc::new(EntityType {
        id: "minecraft:unknown".to_string(),
        versions: VersionRange { min: 0, max: None },
        category: EntityCategory::Misc,
        dimensions: EntityDimensions::default(),
        default_variant: "fallback".to_string(),
        variants: vec![Arc::new(variant)],
    });

    (entity_type, family)
}

trait FiniteTransform {
    fn is_finite(&self) -> bool;
}

impl FiniteTransform for crate::attachment::TransformSpec {
    fn is_finite(&self) -> bool {
        self.translation.iter().all(|value| value.is_finite())
            && self.rotation.iter().all(|value| value.is_finite())
            && self.scale.iter().all(|value| value.is_finite())
    }
}
