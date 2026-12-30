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

mod model_validation;
mod variant_validation;
use model_validation::*;
use variant_validation::*;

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
    include_str!("../data/entities/cushion.json"),
    include_str!("../data/entities/legacy/animal_fish.json"),
    include_str!("../data/entities/legacy/animal_aquatic.json"),
    include_str!("../data/entities/legacy/animal_small.json"),
    include_str!("../data/entities/legacy/animal_land.json"),
    include_str!("../data/entities/legacy/animal_companions.json"),
    include_str!("../data/entities/legacy/animal_farm.json"),
    include_str!("../data/entities/legacy/animal_mounts.json"),
    include_str!("../data/entities/legacy/misc.json"),
    include_str!("../data/entities/legacy/autumn_companion_babies.json"),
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
    include_str!("../data/models/animal/historical_camel.json"),
    include_str!("../data/models/animal/historical_late_animal_land.json"),
    include_str!("../data/models/animal/historical_polar_bear.json"),
    include_str!("../data/models/animal/historical_rabbit.json"),
    include_str!("../data/models/animal/historical_sniffer.json"),
    include_str!("../data/models/animal/historical_strider.json"),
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
    include_str!("../data/models/misc/cushion.json"),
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
    builtin: bool,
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
            .get_or_init(|| {
                let mut catalog = Self::from_json(VERSIONS_JSON, ENTITY_FILES, MODEL_FILES)?;
                catalog.builtin = true;
                Ok(catalog)
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    pub(crate) fn is_builtin(&self) -> bool {
        self.builtin
    }

    fn is_listed_release(&self, data_version: i32) -> bool {
        self.versions
            .iter()
            .any(|(_, version)| *version == data_version)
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
            builtin: false,
            entity_types,
            families,
            texture_aliases: aliases.groups,
            versions,
            fallback,
            fallback_family,
        })
    }

    fn model_version(&self, version: i32) -> i32 {
        // Only the bundled catalog has a chronological release list.
        if self.is_builtin() {
            version.clamp(self.versions[0].1, self.versions.last().unwrap().1)
        } else {
            version
        }
    }

    /// Resolve a virtual texture path to the asset path used by a version.
    pub fn texture_path<'a>(&'a self, path: &'a str, data_version: i32) -> &'a str {
        let data_version = self.model_version(data_version);
        self.texture_aliases
            .iter()
            .filter(|group| group.versions.contains(data_version))
            .find_map(|group| {
                let alias = group.paths.get(path)?;
                let skip = self.is_builtin()
                    && group
                        .skip_on_builtin_releases_from
                        .is_some_and(|cutoff| data_version >= cutoff)
                    && self.is_listed_release(data_version);
                (!skip).then_some(alias.as_str())
            })
            .unwrap_or(path)
    }

    /// Other pack spellings, consulted only after the version's sheet is absent.
    pub fn texture_alternatives<'a>(
        &'a self,
        path: &'a str,
        preferred: &'a str,
    ) -> impl Iterator<Item = &'a str> {
        let groups = &self.texture_aliases;
        // Historical models sometimes specify the old sheet directly.
        std::iter::once(path)
            .chain(
                groups
                    .iter()
                    .rev()
                    .filter_map(move |group| group.paths.get(path).map(String::as_str)),
            )
            .chain(
                groups
                    .iter()
                    .flat_map(|group| &group.paths)
                    .filter(move |(_, old)| *old == path)
                    .map(|(new, _)| new.as_str()),
            )
            .filter(move |candidate| *candidate != preferred)
    }

    pub fn resolve(&self, entity: &Entity, data_version: i32) -> ResolvedEntity {
        let Some(candidates) = self.entity_types.get(&entity.id) else {
            return self.resolve_fallback(entity);
        };

        // Model compatibility does not establish the NBT save format (e.g. arrow shake).
        let model_version = self.model_version(data_version);
        let (entity_type, version_fallback) = self.select_version(candidates, model_version);
        let version_fallback = model_version != data_version
            || version_fallback
            || (self.is_builtin()
                && matches!(
                    entity.id.as_str(),
                    "minecraft:arrow" | "minecraft:spectral_arrow"
                )
                && !crate::monster_state::arrow_version_is_verified(data_version));
        let health_variant = self
            .is_builtin()
            .then(|| crate::monster_health::select_variant(&entity_type, entity, data_version))
            .flatten();
        let (mut variant, variant_fallback) = health_variant
            .map(|variant| (variant, false))
            .unwrap_or_else(|| self.select_variant(&entity_type, entity));
        let profile_fallback = crate::humanoid_state::prepare_mannequin(entity, &mut variant);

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
        if self.is_builtin() {
            crate::villager_state::apply(
                entity,
                data_version,
                &mut variant,
                &mut family,
                &mut pose,
            );
        }
        if family.id == "cushion" {
            // At a cardinal midpoint, Direction.fromYRot rounds toward increasing yaw.
            let quadrant = (f64::from(pose.yaw) / 90.0 + 0.5).floor() as i32 & 3;
            pose.yaw = quadrant as f32 * 90.0;
        }
        let state = resolve_state(entity, data_version);
        if let crate::EntityState::Pillager(pillager) = &state {
            pillager.apply_pose(&mut pose);
        }
        crate::equipment::apply_hands(entity, &mut variant);
        crate::armor::apply_armor(entity, data_version, &mut variant, &mut family, &mut pose);
        let mut code_paths = code_paths(entity, data_version, self.is_builtin());
        crate::animal_state::apply(
            entity,
            data_version,
            self.is_builtin(),
            &mut family,
            &mut variant,
            &mut pose,
            &mut code_paths,
        );
        crate::monster_state::apply(
            entity,
            data_version,
            self.is_builtin(),
            &mut family,
            &mut variant,
            &mut pose,
        );
        crate::humanoid_state::apply(entity, data_version, &mut family, &mut variant, &mut pose);
        let living = matches!(
            entity_type.category,
            EntityCategory::Humanoid | EntityCategory::Animal | EntityCategory::Monster
        ) || matches!(
            entity.id.as_str(),
            "minecraft:armor_stand"
                | "minecraft:iron_golem"
                | "minecraft:snow_golem"
                | "minecraft:copper_golem"
        );
        // The vanilla DragonRenderer draws its body without consulting Invisible.
        let uses_invisible =
            living && !(self.is_builtin() && entity.id == "minecraft:ender_dragon");
        pose.body_hidden = uses_invisible
            && matches!(entity.data.get("Invisible"), Some(blockscope_nbt::NbtValue::Byte(value)) if *value != 0);
        let dimensions = state.dimensions().unwrap_or(entity_type.dimensions);
        if self.is_builtin() {
            code_paths.extend(crate::villager_state::consumed_paths(entity, data_version));
            code_paths.extend(crate::monster_health::consumed_paths(entity, data_version));
        }
        if uses_invisible {
            code_paths.insert("Invisible");
        }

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
            profile_fallback,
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
            // Built-in ranges share models across releases; intermediate data versions
            // can use those models as a fallback but are not audited releases.
            let version_fallback = self.is_builtin() && !self.is_listed_release(data_version);
            return (entry.clone(), version_fallback);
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
            profile_fallback: None,
            code_paths: BTreeSet::new(),
        }
    }
}

/// Top-level NBT keys read by the code-driven state modules.
fn code_paths(entity: &Entity, data_version: i32, builtin: bool) -> BTreeSet<&'static str> {
    let mut paths = BTreeSet::new();
    for source in [
        crate::equipment::consumed_paths(entity),
        crate::armor::consumed_paths(entity),
        crate::animal_state::consumed_paths(entity, data_version, builtin),
        crate::monster_state::consumed_paths(entity, data_version),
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
    // A legacy stand-in can remain useful to snapshots and custom catalogs
    // after the native asset became available in verified built-in releases.
    skip_on_builtin_releases_from: Option<i32>,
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
                uv_scale: [1.0; 2],
                visible_faces: [true; 6],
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
