//! Audit real entity NBT against the built-in catalog.
//!
//! Keep the ordinary entity report stable. The versioned block section uses
//! the scene's saved versions and never publishes arbitrary NBT values.

mod blocks;
mod inventory;
mod paths;
mod registry;

use crate::error::{Error, Result};
use blockscope_core::{DecodeLimits, LitematicFile, LitematicLimits};
use blockscope_entity::{
    Attachment, EntityCatalog, ModelFamily, ModelPart, PoseRules, Predicate, ResolvedEntity,
    ResolvedModel, Tint, VariantModel,
};
use blockscope_material::{AssetSource, EntityMaterialSet, MaterialSet};
use blockscope_nbt::NbtValue;
use blockscope_scene::Entity;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

#[derive(Debug, Default, Serialize)]
pub struct AuditReport {
    entities: u64,
    unique_ids: usize,
    unknown: BTreeMap<String, u64>,
    version_fallback: BTreeMap<String, u64>,
    variant_fallback: BTreeMap<String, u64>,
    by_kind: BTreeMap<String, u64>,
    uncovered_selectors: BTreeMap<String, SelectorGap>,
    unhandled_keys: BTreeMap<String, KeyGap>,
    missing_textures: BTreeMap<String, TextureGap>,
    ids: BTreeMap<String, IdAudit>,
    #[serde(rename = "blockEntities")]
    block_entities: blocks::BlockAudit,
}

#[derive(Debug, Serialize)]
struct IdAudit {
    count: u64,
    known: bool,
    version_fallback: u64,
    variant_fallback: u64,
    kinds: BTreeMap<String, u64>,
    variants: BTreeMap<String, u64>,
    keys: BTreeSet<String>,
    observed: BTreeMap<String, BTreeMap<String, u64>>,
    #[serde(skip)]
    seen: bool,
}

impl Default for IdAudit {
    fn default() -> Self {
        Self {
            count: 0,
            known: true,
            version_fallback: 0,
            variant_fallback: 0,
            kinds: BTreeMap::new(),
            variants: BTreeMap::new(),
            keys: BTreeSet::new(),
            observed: BTreeMap::new(),
            seen: false,
        }
    }
}

#[derive(Debug, Serialize)]
struct SelectorGap {
    id: String,
    variant: String,
    path: String,
    value: String,
    slot: usize,
    count: u64,
}

#[derive(Debug, Serialize)]
struct KeyGap {
    id: String,
    key: String,
    count: u64,
}

#[derive(Debug, Serialize)]
struct TextureGap {
    id: String,
    variant: String,
    path: String,
    count: u64,
}

impl AuditReport {
    fn record(
        &mut self,
        catalog: &EntityCatalog,
        entity: &Entity,
        resolved: &ResolvedEntity,
        data_version: i32,
        materials: Option<&EntityMaterialSet>,
    ) {
        self.entities += 1;
        let id = entity.id.clone();
        let kind = resolved.variant.model_kind().to_string();
        let entry = self.ids.entry(id.clone()).or_default();
        entry.count += 1;
        if !entry.seen {
            entry.known = resolved.known;
            entry.seen = true;
        } else {
            entry.known &= resolved.known;
        }
        entry.version_fallback += u64::from(resolved.version_fallback);
        entry.variant_fallback += u64::from(resolved.variant_fallback);
        *entry.kinds.entry(kind.clone()).or_default() += 1;
        *entry
            .variants
            .entry(resolved.variant.id.clone())
            .or_default() += 1;
        *self.by_kind.entry(kind).or_default() += 1;

        if !resolved.known {
            *self.unknown.entry(id.clone()).or_default() += 1;
        }
        if resolved.version_fallback {
            *self.version_fallback.entry(id.clone()).or_default() += 1;
        }
        if resolved.variant_fallback {
            *self.variant_fallback.entry(id.clone()).or_default() += 1;
        }

        let consumed = consumed_paths(resolved);
        let equine_paths = catalog.equine_consumed_paths(entity, data_version);
        let held_item_paths =
            catalog.held_animal_item_consumed_paths(entity, data_version, resolved);
        let block_equipment_paths = matches!(resolved.model, ResolvedModel::Parts { .. })
            .then(|| blockscope_entity_mesh::audit_block_equipment_reads(entity, data_version))
            .flatten();
        let mut unhandled = BTreeSet::new();
        for (key, value) in &entity.data.entries {
            entry.keys.insert(key.clone());
            if let Some(value) = scalar_display(value) {
                *entry
                    .observed
                    .entry(key.clone())
                    .or_default()
                    .entry(value)
                    .or_default() += 1;
            }
            let exact = match key.as_str() {
                "equipment" => equine_paths
                    .as_ref()
                    .or(held_item_paths.as_ref())
                    .or(block_equipment_paths.as_ref()),
                "HandItems" | "LeftHanded" => held_item_paths.as_ref(),
                "SaddleItem" | "ArmorItem" | "body_armor_item" | "Passengers" | "Attributes"
                | "attributes" => equine_paths.as_ref(),
                _ => None,
            };
            if let Some(exact) = exact {
                // Historical scale lives under Attributes, which the ordinary audit ignores.
                unchecked_animal_paths(value, key, exact, &mut unhandled);
            } else if !is_ignored_key(key) && !consumed.iter().any(|path| top_level(path) == key) {
                unhandled.insert(key.clone());
            }
        }
        for key in unhandled {
            self.unhandled_keys
                .entry(format!("{id}|{key}"))
                .and_modify(|gap| gap.count += 1)
                .or_insert_with(|| KeyGap {
                    id: id.clone(),
                    key,
                    count: 1,
                });
        }

        if let VariantModel::Parts(parts) = &resolved.variant.model {
            for selector in &parts.texture_selectors {
                let Some(value) = selector.source.get(&entity.data) else {
                    continue;
                };
                let key = selector_key(selector, value);
                // An omitted default means an unmatched value intentionally
                // removes the slot (villager level 0, no horse markings).
                let covered = selector.default.is_none()
                    || key.as_ref().is_some_and(|key| {
                        selector.cases.is_empty() || has_selector_case(&selector.cases, key)
                    });
                if covered {
                    continue;
                }
                let value = key.unwrap_or_else(|| "<non-scalar>".to_string());
                let gap_key = format!(
                    "{id}|{}|{}|{value}|{}",
                    resolved.variant.id, selector.source, selector.slot
                );
                self.uncovered_selectors
                    .entry(gap_key)
                    .and_modify(|gap| gap.count += 1)
                    .or_insert(SelectorGap {
                        id: id.clone(),
                        variant: resolved.variant.id.clone(),
                        path: selector.source.to_string(),
                        value,
                        slot: selector.slot,
                        count: 1,
                    });
            }
        }

        if resolved.known
            && let Some(materials) = materials
        {
            let material = materials.resolve(entity, data_version);
            for texture in material.textures.iter().filter(|texture| texture.missing) {
                let gap_key = format!("{id}|{}|{}", resolved.variant.id, texture.path);
                self.missing_textures
                    .entry(gap_key)
                    .and_modify(|gap| gap.count += 1)
                    .or_insert(TextureGap {
                        id: id.clone(),
                        variant: resolved.variant.id.clone(),
                        path: texture.path.clone(),
                        count: 1,
                    });
            }
        }
    }

    fn finish(&mut self) {
        self.unique_ids = self.ids.len();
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

fn has_selector_case(cases: &BTreeMap<String, String>, key: &str) -> bool {
    cases.contains_key(key)
        || cases.contains_key(strip_namespace(key))
        || cases.contains_key(&format!("minecraft:{key}"))
}

fn scalar_display(value: &NbtValue) -> Option<String> {
    match value {
        NbtValue::String(value) => Some(value.clone()),
        NbtValue::Byte(value) => Some(value.to_string()),
        NbtValue::Short(value) => Some(value.to_string()),
        NbtValue::Int(value) => Some(value.to_string()),
        NbtValue::Long(value) => Some(value.to_string()),
        NbtValue::Float(value) if value.is_finite() => Some(value.to_string()),
        NbtValue::Double(value) if value.is_finite() => Some(value.to_string()),
        _ => None,
    }
}

fn strip_namespace(value: &str) -> &str {
    value.strip_prefix("minecraft:").unwrap_or(value)
}

fn top_level(path: &str) -> &str {
    let end = path.find(['.', '[']).unwrap_or(path.len());
    &path[..end]
}

fn unchecked_animal_paths(
    value: &NbtValue,
    path: &str,
    consumed: &BTreeSet<String>,
    unhandled: &mut BTreeSet<String>,
) {
    match value {
        NbtValue::Compound(compound) if !compound.is_empty() => {
            for (key, value) in &compound.entries {
                // Disclose only known save keys, never arbitrary mod or user keys.
                const PUBLIC_FIELDS: &str = "saddle body mainhand offhand head chest legs feet \
                    id Count count tag display color Damage components minecraft:dyed_color rgb \
                    Health Name Base Modifiers Amount Operation UUID base modifiers amount operation";
                let child_path = format!("{path}.{key}");
                if consumed.contains(&child_path)
                    || PUBLIC_FIELDS
                        .split_ascii_whitespace()
                        .any(|field| field == key)
                {
                    unchecked_animal_paths(value, &child_path, consumed, unhandled);
                } else {
                    unhandled.insert(format!("{path}.<other>"));
                }
            }
        }
        NbtValue::List(list) if !list.values.is_empty() => {
            for (index, entry) in list.values.iter().enumerate() {
                unchecked_animal_paths(entry, &format!("{path}[{index}]"), consumed, unhandled);
            }
        }
        _ if !consumed.contains(path) => {
            unhandled.insert(path.into());
        }
        _ => {}
    }
}

fn is_ignored_key(key: &str) -> bool {
    matches!(
        key,
        "id" | "UUID"
            | "Pos"
            | "Motion"
            | "Rotation"
            | "Health"
            | "Invulnerable"
            | "Silent"
            | "NoGravity"
            | "NoAI"
            | "PersistenceRequired"
            | "Air"
            | "FallDistance"
            | "Fire"
            | "PortalCooldown"
            | "HurtTime"
            | "HurtByTimestamp"
            | "DeathTime"
            | "AbsorptionAmount"
            | "Attributes"
            | "ActiveEffects"
            | "Brain"
            | "Leash"
            | "Team"
            | "Tags"
            | "CustomName"
            | "CustomNameVisible"
            | "Glowing"
            | "TicksFrozen"
            | "CanPickUpLoot"
            | "HandDropChances"
            | "ArmorDropChances"
            | "TileX"
            | "TileY"
            | "TileZ"
            | "Fixed"
            | "PickupDelay"
            | "Tame"
            | "Strength"
            | "SpawnData"
            | "Fuse"
            | "TNTFuse"
            | "DragonPhase"
            | "DropItem"
            | "HurtEntities"
            | "PushX"
            | "PushZ"
            | "Life"
            | "LifeTime"
            | "Duration"
            | "Particle"
            | "Radius"
            | "Time"
    )
}

fn consumed_paths(resolved: &ResolvedEntity) -> BTreeSet<String> {
    let mut paths = BTreeSet::new();
    for path in resolved.state.nbt_paths() {
        paths.insert((*path).to_string());
    }
    // Keys read by the code-driven state modules (equipment, armor, saved poses).
    for path in &resolved.code_paths {
        paths.insert((*path).to_string());
    }
    for variant in &resolved.entity_type.variants {
        if let Some(predicate) = &variant.when {
            collect_predicate(predicate, &mut paths);
        }
        collect_variant_model(&variant.model, &mut paths);
    }
    if let ResolvedModel::Parts { family } = &resolved.model {
        collect_family(family, &mut paths);
    }
    match resolved.entity_type.id.as_str() {
        "minecraft:item_frame" | "minecraft:glow_item_frame" => {
            paths.insert("Facing".to_string());
            paths.insert("ItemRotation".to_string());
            paths.insert("Invisible".to_string());
        }
        "minecraft:painting" => {
            paths.insert("Facing".to_string());
            paths.insert("facing".to_string());
        }
        "minecraft:item_display" | "minecraft:block_display" | "minecraft:text_display" => {
            for path in [
                "billboard",
                "item_display",
                "line_width",
                "alignment",
                "text_opacity",
                "default_background",
                "background",
                "shadow",
                "see_through",
            ] {
                paths.insert(path.to_string());
            }
        }
        _ => {}
    }
    paths
}

fn collect_variant_model(model: &VariantModel, paths: &mut BTreeSet<String>) {
    match model {
        VariantModel::Parts(parts) => {
            for selector in &parts.texture_selectors {
                paths.insert(selector.source.to_string());
            }
            if let Some(tint) = &parts.tint {
                collect_tint(tint, paths);
            }
            for tint in parts.texture_tints.iter().flatten() {
                collect_tint(tint, paths);
            }
            if let Some(pose) = &parts.pose {
                collect_pose(pose, paths);
            }
            for attachment in &parts.attachments {
                collect_attachment(attachment, paths);
            }
        }
        VariantModel::Block(block) => {
            paths.insert(block.state.to_string());
        }
        VariantModel::Item(item) => {
            paths.insert(item.stack.to_string());
        }
        VariantModel::Painting(painting) => {
            paths.insert(painting.motive.to_string());
        }
        VariantModel::Billboard(billboard) => {
            if let Some(tint) = &billboard.tint {
                collect_tint(tint, paths);
            }
        }
        VariantModel::Display(display) => {
            paths.insert(display.source.to_string());
            if let Some(transform) = &display.transform {
                paths.insert(transform.to_string());
            }
        }
        VariantModel::Special(_) => {}
    }
}

fn collect_family(family: &ModelFamily, paths: &mut BTreeSet<String>) {
    collect_pose(&family.pose, paths);
    for part in &family.parts {
        collect_part(part, paths);
    }
}

fn collect_part(part: &ModelPart, paths: &mut BTreeSet<String>) {
    if let Some(predicate) = &part.visible_when {
        collect_predicate(predicate, paths);
    }
    for model_box in &part.boxes {
        if let Some(predicate) = &model_box.visible_when {
            collect_predicate(predicate, paths);
        }
    }
    for child in &part.children {
        collect_part(child, paths);
    }
}

fn collect_pose(pose: &PoseRules, paths: &mut BTreeSet<String>) {
    for path in [pose.yaw_source.as_ref(), pose.pitch_source.as_ref()]
        .into_iter()
        .flatten()
    {
        paths.insert(path.to_string());
    }
    for binding in &pose.part_bindings {
        paths.insert(binding.source.to_string());
    }
    for binding in &pose.visibility_bindings {
        paths.insert(binding.source.to_string());
    }
    for binding in &pose.scale_bindings {
        paths.insert(binding.source.to_string());
    }
    for binding in &pose.numeric_scale_bindings {
        paths.insert(binding.source.to_string());
    }
}

fn collect_attachment(attachment: &Attachment, paths: &mut BTreeSet<String>) {
    paths.insert(attachment.source.to_string());
    if let Some(predicate) = &attachment.when {
        collect_predicate(predicate, paths);
    }
    if let Some(offset) = &attachment.display_offset {
        paths.insert(offset.source.to_string());
    }
}

fn collect_tint(tint: &Tint, paths: &mut BTreeSet<String>) {
    if let Tint::Dye { path } = tint {
        paths.insert(path.to_string());
    }
}

fn collect_predicate(predicate: &Predicate, paths: &mut BTreeSet<String>) {
    if let Some(path) = &predicate.path {
        paths.insert(path.to_string());
    }
    for child in predicate.all.iter().flatten() {
        collect_predicate(child, paths);
    }
    for child in predicate.any.iter().flatten() {
        collect_predicate(child, paths);
    }
    if let Some(child) = &predicate.not {
        collect_predicate(child, paths);
    }
}

pub fn audit(
    path: &str,
    json: bool,
    force_limits: bool,
    data_version: Option<i32>,
    jar: Option<&str>,
) -> Result<()> {
    let report = build_report(path, force_limits, data_version, jar)?;

    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }

    println!("entities: {}", report.entities);
    println!("unique ids: {}", report.unique_ids);
    println!("unknown ids: {}", report.unknown.len());
    for (id, count) in &report.unknown {
        println!("  {id} ({count})");
    }
    println!("version fallback ids: {}", report.version_fallback.len());
    for (id, count) in &report.version_fallback {
        println!("  {id} ({count})");
    }
    println!("variant fallback ids: {}", report.variant_fallback.len());
    for (id, count) in &report.variant_fallback {
        println!("  {id} ({count})");
    }
    println!(
        "uncovered selector values: {}",
        report.uncovered_selectors.len()
    );
    for gap in report.uncovered_selectors.values().take(20) {
        println!(
            "  {} variant={} {}={} slot={} ({})",
            gap.id, gap.variant, gap.path, gap.value, gap.slot, gap.count
        );
    }
    println!("unhandled NBT keys: {}", report.unhandled_keys.len());
    for gap in report.unhandled_keys.values().take(20) {
        println!("  {} {} ({})", gap.id, gap.key, gap.count);
    }
    println!("missing entity textures: {}", report.missing_textures.len());
    for gap in report.missing_textures.values().take(30) {
        println!(
            "  {} variant={} {} ({})",
            gap.id, gap.variant, gap.path, gap.count
        );
    }
    println!("kind counts:");
    for (kind, count) in &report.by_kind {
        println!("  {kind}: {count}");
    }
    println!("use --json for per-entity observed values and keys");
    report.block_entities.print();
    Ok(())
}

pub(crate) fn build_report(
    path: &str,
    force_limits: bool,
    data_version: Option<i32>,
    jar: Option<&str>,
) -> Result<AuditReport> {
    build_report_at(
        path,
        force_limits,
        data_version,
        jar,
        &crate::process::root().join("fixtures/private/registry"),
    )
}

fn build_report_at(
    path: &str,
    force_limits: bool,
    data_version: Option<i32>,
    jar: Option<&str>,
    registry_root: &Path,
) -> Result<AuditReport> {
    let bytes = fs::read(path)?;
    let nbt_limits = if force_limits {
        DecodeLimits {
            max_input_bytes: 1 << 40,
            max_decompressed_bytes: 1 << 40,
            max_tags: 100_000_000,
            max_total_bytes: 1 << 40,
            ..DecodeLimits::default()
        }
    } else {
        DecodeLimits::default()
    };
    let file = LitematicFile::parse_bytes(&bytes, &nbt_limits, &LitematicLimits::default())
        .map_err(|error| Error::message(format!("failed to parse litematic: {error}")))?;
    let scene = file
        .into_scene()
        .map_err(|error| Error::message(format!("failed to build scene: {error}")))?;
    let catalog = EntityCatalog::builtin().map_err(|error| Error::message(error.to_string()))?;
    let (materials, block_materials) = if let Some(jar) = jar {
        let mut source = AssetSource::new();
        source
            .add_jar(Path::new(jar))
            .map_err(|error| Error::message(error.to_string()))?;
        let blocks = source
            .fork()
            .and_then(MaterialSet::open)
            .map_err(|error| Error::message(error.to_string()))?;
        (
            Some(EntityMaterialSet::open_with_catalog(source, catalog)),
            Some(blocks),
        )
    } else {
        (None, None)
    };
    let mut report = AuditReport {
        block_entities: blocks::BlockAudit::build(
            &scene,
            registry::Registry::load(registry_root, catalog),
            block_materials.as_ref(),
        ),
        ..Default::default()
    };

    for region in &scene.regions {
        let version = data_version.unwrap_or(if region.data_version != 0 {
            region.data_version
        } else {
            scene.metadata.minecraft_data_version
        });
        for entity in &region.entities {
            let resolved = catalog.resolve(entity, version);
            report.record(catalog, entity, &resolved, version, materials.as_ref());
        }
    }
    report.finish();
    Ok(report)
}

#[cfg(test)]
mod block_tests;

#[cfg(test)]
mod animal_tests;

#[cfg(test)]
mod equipment_block_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn top_level_stops_at_compound_or_list_segments() {
        assert_eq!(top_level("Variant"), "Variant");
        assert_eq!(top_level("HandItems[0].id"), "HandItems");
        assert_eq!(top_level("equipment.body.id"), "equipment");
    }

    #[test]
    fn selector_cases_accept_namespaced_and_bare_strings() {
        let cases = BTreeMap::from([
            ("minecraft:tabby".to_string(), "prefixed".to_string()),
            ("spotted".to_string(), "bare".to_string()),
        ]);
        assert!(has_selector_case(&cases, "minecraft:tabby"));
        assert!(has_selector_case(&cases, "tabby"));
        assert!(has_selector_case(&cases, "spotted"));
        assert!(has_selector_case(&cases, "minecraft:spotted"));
    }

    #[test]
    fn code_driven_state_keys_are_not_reported_as_unhandled() {
        let catalog = EntityCatalog::builtin().unwrap();
        let mut data = blockscope_nbt::NbtCompound::default();
        let empty_list = || {
            NbtValue::List(blockscope_nbt::NbtList::new(
                blockscope_nbt::NbtTagType::Compound,
                vec![NbtValue::Compound(blockscope_nbt::NbtCompound::default())],
            ))
        };
        data.insert("HandItems".to_string(), empty_list());
        data.insert("ArmorItems".to_string(), empty_list());
        let entity = Entity {
            id: "minecraft:zombie".to_string(),
            local_pos: [0.0; 3],
            rotation: [0.0; 2],
            motion: None,
            data,
        };
        let resolved = catalog.resolve(&entity, 3465);
        let consumed = consumed_paths(&resolved);
        for key in ["HandItems", "ArmorItems"] {
            assert!(
                consumed.contains(key),
                "{key} must count as consumed: {consumed:?}"
            );
        }
    }

    #[test]
    #[ignore = "requires BLOCKSCOPE_ALL_ENTITIES_LITEMATIC"]
    fn all_entity_fixture_reports_nbt_state_gaps() {
        let path = std::env::var("BLOCKSCOPE_ALL_ENTITIES_LITEMATIC")
            .expect("BLOCKSCOPE_ALL_ENTITIES_LITEMATIC");
        let report = build_report(&path, true, None, None).unwrap();
        assert_eq!(report.entities, 198_556);
        assert_eq!(report.unique_ids, 124);
        assert_eq!(report.unknown.get("minecraft:player"), Some(&1));
        assert!(
            report.uncovered_selectors.is_empty(),
            "all observed texture selector values should now be covered"
        );
        assert!(
            report.version_fallback.is_empty(),
            "1.20.1 fixture ids must not use version fallback: {:?}",
            report.version_fallback
        );
        assert!(
            report.variant_fallback.is_empty(),
            "1.20.1 fixture ids must not use variant fallback: {:?}",
            report.variant_fallback
        );
        assert!(
            report.missing_textures.is_empty(),
            "the 1.20.1 jar must cover every resolved texture"
        );
        assert!(
            report.ids["minecraft:horse"]
                .observed
                .get("Variant")
                .is_some_and(|values| values.contains_key("1024")),
            "packed horse variants should be visible in the NBT audit"
        );
    }
}
