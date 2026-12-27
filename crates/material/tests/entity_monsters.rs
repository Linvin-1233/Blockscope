use blockscope_material::{AssetSource, EntityMaterialSet};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;
use std::path::Path;

fn entity(id: &str, data: NbtCompound) -> Entity {
    Entity {
        id: id.to_string(),
        local_pos: [0.0, 0.0, 0.0],
        rotation: [0.0, 0.0],
        motion: None,
        data,
    }
}

fn set() -> EntityMaterialSet {
    EntityMaterialSet::open(AssetSource::new()).unwrap()
}

fn paths(material: &blockscope_material::ResolvedEntityMaterial) -> Vec<&str> {
    material
        .textures
        .iter()
        .map(|texture| texture.path.as_str())
        .collect()
}

fn byte(data: &mut NbtCompound, key: &str, value: i8) {
    data.insert(key.to_string(), NbtValue::Byte(value));
}

#[test]
fn single_layer_monsters_use_the_exact_texture_paths() {
    let set = set();
    let cases = [
        ("minecraft:slime", "entity/slime/slime"),
        ("minecraft:magma_cube", "entity/slime/magmacube"),
        ("minecraft:blaze", "entity/blaze/blaze"),
        ("minecraft:ghast", "entity/ghast/ghast"),
        ("minecraft:guardian", "entity/guardian/guardian"),
        ("minecraft:elder_guardian", "entity/guardian/guardian_elder"),
        ("minecraft:wither", "entity/wither/wither"),
        ("minecraft:ravager", "entity/illager/ravager"),
        ("minecraft:vex", "entity/illager/vex"),
        ("minecraft:allay", "entity/allay/allay"),
        ("minecraft:iron_golem", "entity/iron_golem/iron_golem"),
        ("minecraft:snow_golem", "entity/snow_golem/snow_golem"),
        ("minecraft:silverfish", "entity/silverfish/silverfish"),
        ("minecraft:endermite", "entity/endermite/endermite"),
    ];

    for (id, expected) in cases {
        let material = set.resolve(&entity(id, NbtCompound::default()), 4903);
        assert_eq!(paths(&material), vec![expected], "{id}");
    }
}

#[test]
fn layered_monsters_expose_every_texture_slot() {
    let set = set();

    let phantom = set.resolve(&entity("minecraft:phantom", NbtCompound::default()), 4903);
    assert_eq!(
        paths(&phantom),
        vec!["entity/phantom/phantom", "entity/phantom/phantom_eyes"]
    );

    let dragon = set.resolve(
        &entity("minecraft:ender_dragon", NbtCompound::default()),
        4903,
    );
    assert_eq!(
        paths(&dragon),
        vec![
            "entity/enderdragon/dragon",
            "entity/enderdragon/dragon_eyes"
        ]
    );

    let breeze = set.resolve(&entity("minecraft:breeze", NbtCompound::default()), 4903);
    assert_eq!(
        paths(&breeze),
        vec![
            "entity/breeze/breeze",
            "entity/breeze/breeze_eyes",
            "entity/breeze/breeze_wind"
        ]
    );

    let creaking = set.resolve(&entity("minecraft:creaking", NbtCompound::default()), 4903);
    assert_eq!(
        paths(&creaking),
        vec!["entity/creaking/creaking", "entity/creaking/creaking_eyes"]
    );

    let warden = set.resolve(&entity("minecraft:warden", NbtCompound::default()), 4903);
    assert_eq!(
        paths(&warden),
        vec![
            "entity/warden/warden",
            "entity/warden/warden_bioluminescent_layer",
            "entity/warden/warden_pulsating_spots_1",
            "entity/warden/warden_heart",
            "entity/warden/warden_pulsating_spots_2",
            "entity/warden/warden"
        ]
    );
}

#[test]
fn breeze_eyes_use_the_body_atlas_only_in_the_experiment() {
    let set = set();
    let breeze = entity("minecraft:breeze", NbtCompound::default());
    for (version, eyes) in [
        (3698, "entity/breeze/breeze"),
        (3700, "entity/breeze/breeze"),
        (3837, "entity/breeze/breeze_eyes"),
        (3839, "entity/breeze/breeze_eyes"),
    ] {
        let material = set.resolve(&breeze, version);
        assert_eq!(
            paths(&material),
            ["entity/breeze/breeze", eyes, "entity/breeze/breeze_wind"],
            "{version}"
        );
    }
}

#[test]
fn shulker_color_selects_the_dyed_texture() {
    let set = set();

    let mut red = NbtCompound::default();
    byte(&mut red, "Color", 14);
    let red = set.resolve(&entity("minecraft:shulker", red), 4903);
    assert_eq!(paths(&red), vec!["entity/shulker/shulker_red"]);

    let mut light_blue = NbtCompound::default();
    byte(&mut light_blue, "Color", 3);
    let light_blue = set.resolve(&entity("minecraft:shulker", light_blue), 4903);
    assert_eq!(
        paths(&light_blue),
        vec!["entity/shulker/shulker_light_blue"]
    );

    let natural = set.resolve(&entity("minecraft:shulker", NbtCompound::default()), 4903);
    assert_eq!(paths(&natural), vec!["entity/shulker/shulker"]);
}

#[test]
fn hoglin_and_zoglin_babies_use_the_26_2_textures() {
    let set = set();

    let mut baby = NbtCompound::default();
    byte(&mut baby, "IsBaby", 1);

    let hoglin = set.resolve(&entity("minecraft:hoglin", baby.clone()), 4903);
    assert_eq!(paths(&hoglin), vec!["entity/hoglin/hoglin_baby"]);

    let zoglin = set.resolve(&entity("minecraft:zoglin", baby), 4903);
    assert_eq!(paths(&zoglin), vec!["entity/hoglin/zoglin_baby"]);

    let adult = set.resolve(&entity("minecraft:hoglin", NbtCompound::default()), 4903);
    assert_eq!(paths(&adult), vec!["entity/hoglin/hoglin"]);
}

#[test]
fn slime_size_does_not_change_the_material_key_but_keeps_the_texture() {
    let set = set();
    let mut size_three = NbtCompound::default();
    size_three.insert("Size".to_string(), NbtValue::Int(3));

    let slime = set.resolve(&entity("minecraft:slime", size_three.clone()), 4903);
    assert_eq!(paths(&slime), vec!["entity/slime/slime"]);

    let tiny = set.resolve(&entity("minecraft:slime", NbtCompound::default()), 4903);
    assert_eq!(paths(&tiny), vec!["entity/slime/slime"]);
}

#[test]
#[ignore = "requires MINECRAFT_CLIENT_JAR"]
fn every_monster_texture_exists_in_the_26_2_jar() {
    let path = std::env::var("MINECRAFT_CLIENT_JAR").expect("MINECRAFT_CLIENT_JAR");
    let mut source = AssetSource::new();
    source.add_jar(Path::new(&path)).unwrap();
    let set = EntityMaterialSet::open(source).unwrap();

    let mut cases = vec![
        ("minecraft:slime", NbtCompound::default()),
        ("minecraft:magma_cube", NbtCompound::default()),
        ("minecraft:blaze", NbtCompound::default()),
        ("minecraft:ghast", NbtCompound::default()),
        ("minecraft:phantom", NbtCompound::default()),
        ("minecraft:guardian", NbtCompound::default()),
        ("minecraft:elder_guardian", NbtCompound::default()),
        ("minecraft:shulker", NbtCompound::default()),
        ("minecraft:wither", NbtCompound::default()),
        ("minecraft:ender_dragon", NbtCompound::default()),
        ("minecraft:ravager", NbtCompound::default()),
        ("minecraft:vex", NbtCompound::default()),
        ("minecraft:allay", NbtCompound::default()),
        ("minecraft:iron_golem", NbtCompound::default()),
        ("minecraft:snow_golem", NbtCompound::default()),
        ("minecraft:hoglin", NbtCompound::default()),
        ("minecraft:zoglin", NbtCompound::default()),
        ("minecraft:silverfish", NbtCompound::default()),
        ("minecraft:endermite", NbtCompound::default()),
        ("minecraft:breeze", NbtCompound::default()),
        ("minecraft:creaking", NbtCompound::default()),
        ("minecraft:warden", NbtCompound::default()),
    ];

    for color in 0..16 {
        let mut shulker = NbtCompound::default();
        byte(&mut shulker, "Color", color);
        cases.push(("minecraft:shulker", shulker));
    }

    let mut baby = NbtCompound::default();
    byte(&mut baby, "IsBaby", 1);
    cases.push(("minecraft:hoglin", baby.clone()));
    cases.push(("minecraft:zoglin", baby));

    for (id, data) in cases {
        let material = set.resolve(&entity(id, data), 4903);
        for texture in &material.textures {
            assert!(!texture.missing, "{id} is missing texture {}", texture.path);
        }
    }
    assert_eq!(set.diagnostics().missing_textures, 0);
}
