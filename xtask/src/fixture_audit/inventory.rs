use super::registry::Registry;
use blockscope_entity_mesh::block_entity_owner;
use blockscope_mesh::{
    BlockCatalog, ColorBlockCatalog, EndPortalSurface, SignGeometry, block_entity_geometry,
};
use blockscope_scene::BlockStateKey;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct TypeAudit {
    pub registered_versions: Vec<String>,
    pub observed: usize,
    associated_blocks: BTreeSet<String>,
    base_model: Option<&'static str>,
    additional_renderer: Option<&'static str>,
    static_default: Option<&'static str>,
    geometry_evidence: BTreeMap<String, Geometry>,
    unchecked_blocks: BTreeSet<String>,
    missing_layers: Vec<&'static str>,
    tests: Vec<&'static str>,
    pub consumed_paths: BTreeSet<String>,
    pub unchecked_paths: BTreeSet<String>,
    pub geometry_implemented: Option<bool>,
    pub version_verified: bool,
    pub reviewed: bool,
}

#[derive(Debug, Serialize)]
pub(super) struct Geometry {
    source: &'static str,
    append: bool,
    quads: usize,
}

pub(super) fn geometry(state: &BlockStateKey, colors: &ColorBlockCatalog) -> Option<Geometry> {
    let (source, append, quads) = if let Some(layer) = block_entity_geometry(state) {
        (
            "block_entity_geometry",
            layer.append,
            layer.model.quads.len(),
        )
    } else if let Some(sign) = SignGeometry::from_state(state) {
        ("SignGeometry", false, sign.model().quads.len())
    } else if EndPortalSurface::from_state(state).is_some() {
        (
            "EndPortalSurface",
            false,
            colors.resolve(state).model.quads.len(),
        )
    } else {
        // A generic fallback cube cannot establish ordinary model ownership.
        return None;
    };
    (quads != 0).then_some(Geometry {
        source,
        append,
        quads,
    })
}

pub(super) fn inventory(
    registry: &Registry,
    colors: &ColorBlockCatalog,
) -> BTreeMap<String, TypeAudit> {
    let mut ids = BTreeMap::<String, TypeAudit>::new();
    for release in &registry.versions {
        let Some(report) = &release.report else {
            continue;
        };
        for id in report.types.entries.keys() {
            ids.entry(id.clone())
                .or_default()
                .registered_versions
                .push(release.label.clone());
        }
        for block in report.blocks.entries.keys() {
            if let Some(id) = block_entity_owner(block, release.data_version)
                && report.types.entries.contains_key(id)
                && let Some(entry) = ids.get_mut(id)
            {
                entry.associated_blocks.insert(block.clone());
            }
        }
    }
    for (id, entry) in &mut ids {
        entry.probe(id, colors);
    }
    ids
}

impl TypeAudit {
    fn probe(&mut self, id: &str, colors: &ColorBlockCatalog) {
        // Probe static layers independently of saved records and resources.
        // These are implementation witnesses, never client-version comparisons.
        for block in &self.associated_blocks {
            let mut state = BlockStateKey::simple(block);
            if id == "minecraft:lectern" {
                state.properties.insert("has_book".into(), "true".into());
            }
            if let Some(layer) = geometry(&state, colors) {
                if layer.append {
                    self.base_model = Some("ordinary");
                    self.additional_renderer = Some(layer.source);
                } else {
                    self.base_model = Some(layer.source);
                }
                self.geometry_evidence.insert(state.canonical(), layer);
            } else {
                self.unchecked_blocks.insert(block.clone());
            }
        }
        // The beacon's three boxes and the projected gateway surface are
        // real geometry, but neither provider builds the world-dependent beam.
        if matches!(id, "minecraft:beacon" | "minecraft:end_gateway") {
            self.missing_layers.push("beam");
        }
        if !self.geometry_evidence.is_empty() {
            self.geometry_implemented =
                Some(self.unchecked_blocks.is_empty() && self.missing_layers.is_empty());
            self.tests.push(match id {
                "minecraft:sign" | "minecraft:hanging_sign" => "crates/mesh/tests/signs.rs",
                "minecraft:end_gateway" | "minecraft:end_portal" => "crates/mesh/tests/surface.rs",
                "minecraft:chest" | "minecraft:trapped_chest" | "minecraft:ender_chest" => {
                    "crates/material/tests/synthetic_pack.rs"
                }
                _ => "crates/mesh/tests/block_entities.rs",
            });
        }
        self.static_default = match id {
            "minecraft:chest" | "minecraft:trapped_chest" | "minecraft:ender_chest" => {
                Some("closed, single, north")
            }
            "minecraft:shulker_box" => Some("closed, up"),
            "minecraft:bed" => Some("foot, north"),
            "minecraft:sign" | "minecraft:hanging_sign" | "minecraft:skull" => {
                Some("rotation 0, wall north")
            }
            "minecraft:banner" => Some("rotation 0, wall north, phase 0"),
            "minecraft:decorated_pot" => Some("north, undecorated"),
            "minecraft:copper_golem_statue" => Some("standing, north"),
            "minecraft:lectern" => Some("no book unless has_book=true"),
            "minecraft:enchanting_table" => Some("resting book"),
            "minecraft:bell" => Some("resting"),
            "minecraft:beacon" => Some("base only"),
            "minecraft:conduit" => Some("inactive"),
            "minecraft:end_gateway" | "minecraft:end_portal" => Some("static surface"),
            _ => None,
        };
        // Dispatch information is useful even when we cannot prove a complete
        // base model or trace any fields in this particular fixture.
        self.additional_renderer = match id {
            "minecraft:sign" | "minecraft:hanging_sign" => Some("sign_quads"),
            "minecraft:banner" | "minecraft:skull" | "minecraft:decorated_pot" => {
                Some("surfaces::prepare")
            }
            "minecraft:campfire"
            | "minecraft:shelf"
            | "minecraft:vault"
            | "minecraft:brushable_block" => Some("items::append"),
            "minecraft:mob_spawner" | "minecraft:trial_spawner" => Some("displays::append"),
            "minecraft:piston" => Some("piston::Models::append"),
            "minecraft:test_instance_block" => Some("test_instance::append"),
            _ => self.additional_renderer,
        };
    }
}
