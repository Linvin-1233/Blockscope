use blockscope_entity::{EntityCatalog, ModelFamily, ModelPart, ResolvedModel, VariantModel};
use blockscope_mesh::RenderLayer;
use blockscope_nbt::NbtCompound;
use blockscope_scene::Entity;
use std::path::Path;

// Load the real misc registry plus only the families that file references, so
// this slice can verify the leash-knot replacement before the parent catalog
// includes the new model file.
fn catalog() -> EntityCatalog {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let entities = std::fs::read_to_string(root.join("data/entities/misc.json"))
        .expect("misc entity registry");
    let model_paths = [
        "data/models/misc/leash_knot.json",
        "data/models/misc/armor_stand.json",
        "data/models/humanoid/zombie.json",
        "data/models/humanoid/mannequin.json",
        "data/models/misc.json",
    ];
    let models: Vec<String> = model_paths
        .iter()
        .map(|path| {
            std::fs::read_to_string(root.join(path))
                .unwrap_or_else(|error| panic!("{path}: {error}"))
        })
        .collect();
    let model_refs: Vec<&str> = models.iter().map(String::as_str).collect();
    EntityCatalog::from_json(
        include_str!("../data/versions.json"),
        &[&entities],
        &model_refs,
    )
    .unwrap()
}

fn entity(id: &str) -> Entity {
    Entity {
        id: format!("minecraft:{id}"),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data: NbtCompound::default(),
    }
}

fn family(resolved: &blockscope_entity::ResolvedEntity) -> &ModelFamily {
    match &resolved.model {
        ResolvedModel::Parts { family } => family,
        _ => panic!("expected parts model for {}", resolved.entity_type.id),
    }
}

fn part<'a>(family: &'a ModelFamily, name: &str) -> &'a ModelPart {
    fn walk<'a>(parts: &'a [ModelPart], name: &str) -> Option<&'a ModelPart> {
        for part in parts {
            if part.name == name {
                return Some(part);
            }
            if let Some(found) = walk(&part.children, name) {
                return Some(found);
            }
        }
        None
    }
    walk(&family.parts, name).unwrap_or_else(|| panic!("part {name} not found"))
}

#[test]
fn leash_knot_resolves_to_the_26_2_parts_family_and_static_knot_box() {
    let catalog = catalog();
    for data_version in [4903, 5023] {
        let resolved = catalog.resolve(&entity("leash_knot"), data_version);
        assert!(resolved.known);
        assert!(!resolved.version_fallback, "{data_version}");
        assert_eq!(resolved.variant.id, "default");
        assert_eq!(resolved.variant.model_kind(), "parts");
        assert!(!resolved.variant.reviewed);
        assert_eq!(resolved.variant.source_version, "26.2");
        assert_eq!(resolved.dimensions.width, 0.375);
        assert_eq!(resolved.dimensions.height, 0.5);

        let family = family(&resolved);
        assert_eq!(family.id, "leash_knot");
        assert_eq!(family.texture_size, [32, 32]);
        assert_eq!(family.translation, [0.0, 0.0, 0.0]);
        assert!(!family.reviewed);
        assert_eq!(family.source_version, "26.2");

        let VariantModel::Parts(parts) = &resolved.variant.model else {
            panic!("leash knot must not use a special handler");
        };
        assert_eq!(parts.textures, ["entity/lead_knot/lead_knot"]);

        let knot = part(family, "knot");
        assert_eq!(knot.pivot, [0.0, 0.0, 0.0]);
        assert_eq!(knot.rotation, [0.0, 0.0, 0.0]);
        // LeashKnotRenderer applies scale(-1, -1, 1) around the entity origin.
        // The baked box spans y -8..0, so the mirrored static result is y 0..8.
        assert_eq!(knot.scale, [-1.0, -1.0, 1.0]);
        assert_eq!(knot.boxes.len(), 1);
        let cube = &knot.boxes[0];
        assert_eq!(cube.from, [-3.0, -8.0, -3.0]);
        assert_eq!(cube.to, [3.0, 0.0, 3.0]);
        assert_eq!(cube.uv, [0.0, 0.0]);
        assert_eq!(cube.texture, 0);
        assert_eq!(cube.inflate, 0.0);
        assert!(!cube.mirror);
        // EntityModel's default render type in 26.2 is entityCutout.
        assert_eq!(cube.layer, Some(RenderLayer::Cutout));
    }
}

#[test]
fn leash_knot_only_covers_the_inspected_release_window() {
    let catalog = catalog();
    for data_version in [4786, 4903, 5023] {
        assert!(
            !catalog
                .resolve(&entity("leash_knot"), data_version)
                .version_fallback,
            "26.1/26.2/26.3 window at {data_version}"
        );
    }
    for data_version in [4785, 5024] {
        assert!(
            catalog
                .resolve(&entity("leash_knot"), data_version)
                .version_fallback,
            "outside window at {data_version}"
        );
    }
}

#[test]
fn leash_knot_has_no_missing_special_handler() {
    let catalog = catalog();
    let report = catalog.coverage();

    assert!(!report.special_handlers.contains("leash_knot"));
    assert!(report.missing_handlers.is_empty());
    assert!(
        catalog
            .entity_types()
            .flat_map(|entity_type| &entity_type.variants)
            .all(|variant| variant.model_kind() != "special"),
        "the actual misc registry must no longer contain special variants"
    );
}
