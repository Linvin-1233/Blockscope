use blockscope_entity::{EntityCatalog, ModelFamily, ResolvedModel};
use blockscope_nbt::{NbtCompound, NbtList, NbtTagType, NbtValue};
use blockscope_scene::Entity;

fn catalog() -> EntityCatalog {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/models/misc/armor_stand.json");
    let models = std::fs::read_to_string(path).expect("armor stand model file");
    let entities = r#"{"schemaVersion":1,"entities":[{
        "id":"minecraft:armor_stand","versions":{"min":3463,"max":null},
        "category":"misc","dimensions":{"width":0.5,"height":1.975},
        "defaultVariant":"default","variants":[{"id":"default","model":{
            "kind":"parts","family":"armor_stand_exact",
            "textures":["entity/armorstand/armorstand"]},
            "reviewed":false,"sourceVersion":"26.2"}]}]}"#;
    EntityCatalog::from_json(
        include_str!("../data/versions.json"),
        &[entities],
        &[&models],
    )
    .unwrap()
}

fn entity(data: NbtCompound) -> Entity {
    Entity {
        id: "minecraft:armor_stand".to_string(),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data,
    }
}

fn family() -> ModelFamily {
    let resolved = catalog().resolve(&entity(NbtCompound::default()), 4903);
    let ResolvedModel::Parts { family } = resolved.model else {
        panic!("expected parts");
    };
    (*family).clone()
}

#[test]
fn adult_stand_preserves_all_ten_vanilla_cubes_and_their_uv_dimensions() {
    let family = family();
    assert_eq!(family.texture_size, [64, 64]);
    assert_eq!(family.source_version, "26.2");
    assert!(!family.reviewed);
    assert_eq!(family.parts.len(), 10);
    assert!(!family.all_part_names().contains(&"hat"));
    let expected = [
        (
            "head",
            [0.0, 23.0, 0.0],
            [-1.0, 23.0, -1.0],
            [1.0, 30.0, 1.0],
            [0.0, 0.0],
            false,
        ),
        (
            "body",
            [0.0, 24.0, 0.0],
            [-6.0, 21.0, -1.5],
            [6.0, 24.0, 1.5],
            [0.0, 26.0],
            false,
        ),
        (
            "right_arm",
            [-5.0, 22.0, 0.0],
            [-7.0, 12.0, -1.0],
            [-5.0, 24.0, 1.0],
            [24.0, 0.0],
            false,
        ),
        (
            "left_arm",
            [5.0, 22.0, 0.0],
            [5.0, 12.0, -1.0],
            [7.0, 24.0, 1.0],
            [32.0, 16.0],
            true,
        ),
        (
            "right_leg",
            [-1.9, 12.0, 0.0],
            [-2.9, 1.0, -1.0],
            [-0.9, 12.0, 1.0],
            [8.0, 0.0],
            false,
        ),
        (
            "left_leg",
            [1.9, 12.0, 0.0],
            [0.9, 1.0, -1.0],
            [2.9, 12.0, 1.0],
            [40.0, 16.0],
            true,
        ),
        (
            "right_body_stick",
            [0.0, 24.0, 0.0],
            [-3.0, 14.0, -1.0],
            [-1.0, 21.0, 1.0],
            [16.0, 0.0],
            false,
        ),
        (
            "left_body_stick",
            [0.0, 24.0, 0.0],
            [1.0, 14.0, -1.0],
            [3.0, 21.0, 1.0],
            [48.0, 16.0],
            false,
        ),
        (
            "shoulder_stick",
            [0.0, 24.0, 0.0],
            [-4.0, 12.0, -1.0],
            [4.0, 14.0, 1.0],
            [0.0, 48.0],
            false,
        ),
        (
            "base",
            [0.0, 12.0, 0.0],
            [-6.0, 0.0, -6.0],
            [6.0, 1.0, 6.0],
            [0.0, 32.0],
            false,
        ),
    ];
    for (name, pivot, from, to, uv, mirror) in expected {
        let part = family.parts.iter().find(|part| part.name == name).unwrap();
        assert_eq!(part.pivot, pivot, "{name} pivot");
        assert_eq!(part.boxes.len(), 1, "{name}");
        let cube = &part.boxes[0];
        assert_eq!(cube.from, from, "{name} from");
        assert_eq!(cube.to, to, "{name} to");
        assert_eq!(cube.uv, uv, "{name} uv");
        assert_eq!(cube.mirror, mirror, "{name} mirror");
    }
}

#[test]
fn stand_keeps_default_limb_poses_arms_hidden_and_base_visible() {
    let resolved = catalog().resolve(&entity(NbtCompound::default()), 4903);
    for name in ["right_arm", "left_arm"] {
        assert!(resolved.pose.hidden_parts.contains(name));
    }
    assert!(!resolved.pose.hidden_parts.contains("base"));
    for (name, rotation) in [
        ("left_arm", [-10.0, 0.0, -10.0]),
        ("right_arm", [-15.0, 0.0, 10.0]),
        ("left_leg", [-1.0, 0.0, -1.0]),
        ("right_leg", [1.0, 0.0, 1.0]),
    ] {
        assert_eq!(resolved.pose.part_rotations.get(name), Some(&rotation));
    }
}

#[test]
fn saved_body_pose_drives_every_decorative_stick_and_visibility_is_saved() {
    let mut pose = NbtCompound::default();
    pose.insert(
        "Body".to_string(),
        NbtValue::List(NbtList::new(
            NbtTagType::Float,
            vec![
                NbtValue::Float(1.0),
                NbtValue::Float(2.0),
                NbtValue::Float(3.0),
            ],
        )),
    );
    let mut data = NbtCompound::default();
    data.insert("Pose".to_string(), NbtValue::Compound(pose));
    data.insert("ShowArms".to_string(), NbtValue::Byte(1));
    data.insert("NoBasePlate".to_string(), NbtValue::Byte(1));
    let resolved = catalog().resolve(&entity(data), 4903);
    for name in [
        "body",
        "right_body_stick",
        "left_body_stick",
        "shoulder_stick",
    ] {
        assert_eq!(
            resolved.pose.part_rotations.get(name),
            Some(&[1.0, 2.0, 3.0])
        );
    }
    assert!(!resolved.pose.hidden_parts.contains("right_arm"));
    assert!(!resolved.pose.hidden_parts.contains("left_arm"));
    assert!(resolved.pose.hidden_parts.contains("base"));
}

#[test]
fn small_stand_preserves_original_cuboid_dimensions_and_default_pose_rules() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/models/misc/armor_stand.json");
    let models = std::fs::read_to_string(path).unwrap();
    let catalog =
        EntityCatalog::from_json(include_str!("../data/versions.json"), &[], &[&models]).unwrap();
    let adult = catalog
        .families()
        .find(|f| f.id == "armor_stand_exact")
        .unwrap();
    let small = catalog
        .families()
        .find(|f| f.id == "armor_stand_small_exact")
        .unwrap();
    assert_eq!(small.pose, adult.pose);
    assert!(!small.reviewed);
    assert_eq!(small.parts.len(), 10);
    for part in &small.parts {
        let original = adult.parts.iter().find(|p| p.name == part.name).unwrap();
        let scale = if part.name == "head" { 0.75 } else { 0.5 };
        assert_eq!(part.scale, [scale; 3]);
        let cube = &part.boxes[0];
        let source = &original.boxes[0];
        assert_eq!(cube.uv, source.uv);
        assert_eq!(cube.mirror, source.mirror);
        for axis in 0..3 {
            assert!(
                ((cube.to[axis] - cube.from[axis]) - (source.to[axis] - source.from[axis])).abs()
                    < 1e-5
            );
        }
    }
}
