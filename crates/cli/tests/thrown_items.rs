mod support;

use blockscope_entity_mesh::prepare_scene_mesh;
use blockscope_material::{AssetSource, MaterialSet};
use blockscope_render::{
    Camera, LightingProfile, RenderBackend, RenderOptions, render_mesh_with_textures,
};
use std::fs;
use support::*;

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

// Two overlapping front faces at different depths and a blue underside. The
// ground translation deliberately puts the centre away from the entity pivot.
fn pack(root: &std::path::Path) -> MaterialSet {
    let dir = root.join("assets/minecraft");
    for folder in ["models/item", "textures/item", "items"] {
        fs::create_dir_all(dir.join(folder)).unwrap();
    }
    for (name, color) in [("red", RED), ("green", GREEN), ("blue", BLUE)] {
        let file = fs::File::create(dir.join(format!("textures/item/{name}.png"))).unwrap();
        let mut encoder = png::Encoder::new(file, 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&color).unwrap();
        writer.finish().unwrap();
    }
    fs::write(
        dir.join("models/item/splash_potion.json"),
        r##"{
          "display":{"ground":{"translation":[1,1,0]}},
          "textures":{"back":"item/red","front":"item/green","bottom":"item/blue"},
          "elements":[
            {"from":[2,4,4],"to":[14,12,6],"faces":{"south":{"texture":"#back"}}},
            {"from":[8,4,10],"to":[14,12,12],"faces":{"south":{"texture":"#front"}}},
            {"from":[2,4,4],"to":[14,12,12],"faces":{"down":{"texture":"#bottom"}}}
          ]
        }"##,
    )
    .unwrap();
    fs::write(
        dir.join("items/splash_potion.json"),
        r#"{"model":{"type":"minecraft:model","model":"minecraft:item/splash_potion"}}"#,
    )
    .unwrap();
    let mut source = AssetSource::new();
    source.add_dir(root).unwrap();
    MaterialSet::open(source).unwrap()
}

fn scene(id: &str, version: i32, angled: bool) -> blockscope_scene::Scene {
    let mut data = string("id", id);
    data.extend(double_list("Pos", &[0.5; 3]));
    data.extend(float_list("Rotation", &[73.0, -21.0]));
    if id == "minecraft:firework_rocket" {
        data.extend(named(1, "ShotAtAngle", &[u8::from(angled)]));
        let mut stack = string("id", "minecraft:splash_potion");
        stack.extend(int("count", 1));
        data.extend(compound("FireworksItem", &stack));
    }
    let region = region_with_palette_and_lists(
        "flight",
        [16, -16, 32],
        [1; 3],
        None,
        &[palette_entry("minecraft:air")],
        &[0],
        &RegionLists {
            entities: vec![compound_payload(&data)],
            ..Default::default()
        },
    );
    let bytes = litematic(
        7,
        None,
        version,
        &metadata("item", [1; 3], 1, 1, 0),
        &[region],
    );
    blockscope_core::LitematicFile::parse_bytes(&bytes, &Default::default(), &Default::default())
        .unwrap()
        .into_scene()
        .unwrap()
}

#[test]
fn thrown_models_keep_ground_offset_depth_and_facing_across_views() {
    let temp = tempfile::tempdir().unwrap();
    let materials = pack(temp.path());
    for (id, version, angled) in [
        ("minecraft:potion", 3839, false),
        ("minecraft:splash_potion", 4325, false),
        ("minecraft:firework_rocket", 4903, false),
        ("minecraft:firework_rocket", 4903, true),
    ] {
        let scene = scene(id, version, angled);
        let prepared = prepare_scene_mesh(
            &scene,
            Some(&materials),
            &Default::default(),
            Default::default(),
            None,
        )
        .unwrap();
        assert_eq!(prepared.report.entities.rendered, 1, "{id}");
        for (yaw, elevation) in [(90., 0.), (0., 0.), (180., 0.), (270., 0.), (37., 54.)] {
            let options = RenderOptions {
                backend: RenderBackend::Cpu,
                width: 192,
                height: 192,
                supersample: 1,
                lighting: LightingProfile::FlatV1,
                yaw,
                elevation,
                render_bounds: Some(prepared.render_bounds),
                ..Default::default()
            };
            let camera = Camera::new(&scene.bounds, &options).unwrap();
            let origin = camera.project([16.5, -15.5, 32.5]);
            let image =
                render_mesh_with_textures(&scene, &prepared.mesh, &options, &prepared.textures)
                    .unwrap();
            let sample = |x: f64, y: f64| {
                let u = (origin[0] + x * camera.scale()) as usize;
                let v = (origin[1] - y * camera.scale()) as usize;
                image.rgba.as_chunks::<4>().0[v * 192 + u]
            };
            let view = format!("{id} angled={angled} yaw={yaw} elevation={elevation}");
            if angled {
                assert_eq!(sample(0.25, -0.125), BLUE, "{view}");
                assert_eq!(sample(-0.125, 0.125), BLUE, "{view}");
            } else {
                assert_eq!(sample(-0.125, 0.), RED, "{view}");
                assert_eq!(sample(0.25, 0.), GREEN, "{view}");
                assert_eq!(sample(0.25, 0.28), GREEN, "{view}");
                assert_eq!(sample(0.25, -0.23), [0; 4], "{view}");
            }
        }
        assert!(prepared.mesh.has_billboards());
        assert_eq!(prepared.render_bounds.min, [15, -17, 31]);
        assert_eq!(prepared.render_bounds.max_exclusive, [18, -14, 34]);
    }
}
