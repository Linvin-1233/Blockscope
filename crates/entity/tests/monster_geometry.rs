use blockscope_entity::{EntityCatalog, ModelFamily, ModelPart};
use std::path::Path;

fn family(file: &str, id: &str) -> ModelFamily {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("data/models/monster")
        .join(format!("{file}.json"));
    let json = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let catalog =
        EntityCatalog::from_json(include_str!("../data/versions.json"), &[], &[&json]).unwrap();
    catalog
        .families()
        .find(|family| family.id == id)
        .unwrap_or_else(|| panic!("missing family {id}"))
        .clone()
}

fn part<'a>(parts: &'a [ModelPart], name: &str) -> &'a ModelPart {
    fn find<'a>(parts: &'a [ModelPart], name: &str) -> Option<&'a ModelPart> {
        for part in parts {
            if part.name == name {
                return Some(part);
            }
            if let Some(found) = find(&part.children, name) {
                return Some(found);
            }
        }
        None
    }
    find(parts, name).unwrap_or_else(|| panic!("missing part {name}"))
}

#[test]
fn first_monster_batch_has_exact_baked_geometry_and_provenance() {
    for id in ["slime", "magma_cube", "blaze", "shulker", "iron_golem"] {
        let family = family(id, id);
        assert_eq!(family.source_version, "26.2", "{id}");
        assert!(!family.reviewed, "{id} still requires independent review");
    }
    let slime = family("slime", "slime");
    let inner = part(&slime.parts, "cube");
    assert_eq!(inner.boxes[0].from, [-3.0, 1.0, -3.0]);
    assert_eq!(inner.boxes[0].to, [3.0, 7.0, 3.0]);
    assert_eq!(inner.boxes[0].uv, [0.0, 16.0]);
    let outer = part(&slime.parts, "outer_cube");
    assert_eq!(outer.boxes[0].from, [-4.0, 0.0, -4.0]);
    assert_eq!(outer.boxes[0].to, [4.0, 8.0, 4.0]);
    assert_eq!(outer.boxes[0].uv, [0.0, 0.0]);

    let shulker = family("shulker", "shulker");
    let lid = part(&shulker.parts, "lid");
    assert_eq!(lid.boxes[0].from, [-8.0, -12.0, -8.0]);
    assert_eq!(lid.boxes[0].to, [8.0, 16.0, 8.0]);
    let base = part(&shulker.parts, "base");
    assert_eq!(base.boxes[0].from, [-8.0, -8.0, -8.0]);
    assert_eq!(base.boxes[0].to, [8.0, 8.0, 8.0]);
}

#[test]
fn second_monster_batch_preserves_heads_and_box_unwrap_dimensions() {
    for (id, head) in [
        ("guardian", Some("head")),
        ("ravager", Some("head")),
        ("wither", Some("center_head")),
        ("snow_golem", Some("head")),
        ("silverfish", None),
    ] {
        let family = family(id, id);
        assert_eq!(family.pose.head_part.as_deref(), head, "{id}");
        assert!(!family.reviewed, "{id}");
        assert_eq!(family.source_version, "26.2", "{id}");
    }
    let guardian = family("guardian", "guardian");
    assert_eq!(part(&guardian.parts, "head").boxes.len(), 5);
    assert_eq!(part(&guardian.parts, "tail2").boxes.len(), 2);
    let wither = family("wither", "wither");
    assert_eq!(part(&wither.parts, "ribcage").boxes.len(), 4);
}

#[test]
fn third_monster_batch_preserves_baby_uvs_and_exact_eye_pass() {
    for (file, id) in [
        ("phantom", "phantom"),
        ("endermite", "endermite"),
        ("hoglin", "hoglin"),
        ("hoglin", "hoglin_baby"),
        ("zoglin", "zoglin"),
        ("zoglin", "zoglin_baby"),
    ] {
        let family = family(file, id);
        assert_eq!(family.source_version, "26.2");
        assert!(!family.reviewed);
    }
    let adult = family("hoglin", "hoglin");
    let baby = family("hoglin", "hoglin_baby");
    assert_eq!(adult.texture_size, [128, 64]);
    assert_eq!(baby.texture_size, [64, 64]);
    assert_eq!(part(&adult.parts, "mane").boxes[0].inflate, 0.001);
    let phantom = family("phantom", "phantom");
    let head = part(&phantom.parts, "head");
    assert_eq!(head.boxes.len(), 2);
    assert_eq!(head.boxes[0].from, head.boxes[1].from);
    assert_eq!(head.boxes[1].texture, 1);
    assert_eq!(head.boxes[1].inflate, 0.0);
}

#[test]
fn fourth_monster_batch_does_not_fabricate_plane_thickness() {
    for id in ["vex", "allay"] {
        let family = family(id, id);
        let wing = &part(&family.parts, "right_wing").boxes[0];
        assert_eq!(wing.from[0], wing.to[0], "{id}");
        assert_eq!(wing.inflate, 0.0, "{id}");
        assert_eq!(wing.uv, [16.0, 14.0], "{id}");
        assert!(!family.reviewed);
    }
    let creaking = family("creaking", "creaking");
    let head = part(&creaking.parts, "head");
    assert_eq!(head.boxes.len(), 8);
    assert_eq!(head.boxes[2].from[2], head.boxes[2].to[2]);
    assert_eq!(head.boxes[2].inflate, 0.0);
}

#[test]
fn dragon_preserves_zero_height_wings_and_repeated_neck_tail_segments() {
    let dragon = family("ender_dragon", "ender_dragon");
    assert_eq!(dragon.texture_size, [256, 256]);
    for name in ["right_wing", "right_wing_tip", "left_wing", "left_wing_tip"] {
        let wing = part(&dragon.parts, name);
        let plane = &wing.boxes[1];
        assert_eq!(plane.from[1], plane.to[1], "{name}");
        assert_eq!(plane.inflate, 0.0, "{name}");
        assert_eq!(plane.uv[0], -56.0, "{name}");
    }
    assert_eq!(part(&dragon.parts, "neck4").boxes.len(), 4);
    assert_eq!(part(&dragon.parts, "tail11").boxes.len(), 4);
    assert!(!dragon.reviewed);
}

#[test]
fn warden_uses_exact_retained_overlay_layers_without_thickening_planes() {
    let warden = family("warden", "warden");
    assert_eq!(part(&warden.parts, "head").boxes.len(), 4);
    assert_eq!(part(&warden.parts, "body").boxes.len(), 4);
    assert_eq!(part(&warden.parts, "right_leg").boxes.len(), 4);
    let tendril = &part(&warden.parts, "right_tendril").boxes;
    assert_eq!(tendril.len(), 2);
    assert_eq!(tendril[0].from[2], tendril[0].to[2]);
    assert_eq!(tendril[0].inflate, 0.0);
    assert_eq!(tendril[1].texture, 5);
    assert_eq!(part(&warden.parts, "body").boxes[2].texture, 3);
    assert_eq!(part(&warden.parts, "body").boxes[3].texture, 4);
    assert!(!warden.reviewed);
}

#[test]
fn remaining_monsters_preserve_unscaled_unwraps_and_distinct_wind_atlas() {
    let ghast = family("ghast", "ghast");
    let body = &part(&ghast.parts, "body").boxes[0];
    assert_eq!(body.to[0] - body.from[0], 16.0);
    assert_eq!(part(&ghast.parts, "body").pivot, [0.0, 6.4, 0.0]);
    assert_eq!(ghast.translation, [0.0, 0.0035, 0.0]);
    let elder = family("elder_guardian", "elder_guardian");
    let head = &part(&elder.parts, "head").boxes[0];
    assert_eq!(head.to[0] - head.from[0], 12.0);
    assert_eq!(elder.translation, [0.0, 0.00135, 0.0]);
    let breeze = family("breeze", "breeze");
    assert_eq!(breeze.texture_size, [32, 32]);
    assert_eq!(breeze.texture_sizes.get(&2), Some(&[128, 128]));
    assert_eq!(part(&breeze.parts, "eyes").boxes.len(), 4);
    assert_eq!(part(&breeze.parts, "wind_top").boxes.len(), 3);
    for family in [ghast, elder, breeze] {
        assert!(!family.reviewed);
        assert_eq!(family.source_version, "26.2");
    }
}
