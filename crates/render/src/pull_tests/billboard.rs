use super::*;
use nbt::*;

fn parse(region: Vec<u8>) -> blockscope_scene::Scene {
    let bytes = litematic(7, None, 3955, &[], &[region]);
    blockscope_core::LitematicFile::parse_for_render(
        &bytes,
        &Default::default(),
        &Default::default(),
    )
    .unwrap()
    .into_scene()
    .unwrap()
}

#[test]
fn spawner_wraps_the_billboard_rotation() {
    let render = |mode, rotation: [f32; 2]| {
        let mut transform = float_list("scale", &[1.4, 0.55, 0.5]);
        transform.extend(float_list("translation", &[-0.7, -0.275, -0.25]));
        let mut entity = glass_display(mode, [0.; 3], compound("transformation", &transform));
        entity.extend(float_list("Rotation", &rotation));
        let mut tile = string("id", "minecraft:mob_spawner");
        for key in ["x", "y", "z"] {
            tile.extend(int(key, 1));
        }
        tile.extend(compound("SpawnData", &compound("entity", &entity)));
        let scene = parse(region_with_palette_and_lists(
            "r",
            [0; 3],
            [4; 3],
            None,
            &[
                palette_entry("minecraft:air"),
                palette_entry("minecraft:spawner"),
            ],
            &[1 << 42, 0],
            &RegionLists {
                tile_entities: vec![compound_payload(&tile)],
                ..Default::default()
            },
        ));
        render_display_scene(&scene, 385, 90., 0.)
    };
    for (mode, fixed) in [
        ("center", [90., 0.]),
        ("vertical", [90., 35.]),
        ("horizontal", [80., 0.]),
    ] {
        let reference = render("fixed", fixed);
        assert!(reference.as_chunks::<4>().0.iter().any(|p| p[3] == 128));
        assert_coverage(&render(mode, [80., 35.]), &reference);
    }
}

#[cfg(feature = "gpu")]
fn viewer_frame(
    materials: &blockscope_material::MaterialSet,
    entity: &[u8],
    yaw: f32,
    elevation: f32,
) -> Option<Vec<u8>> {
    let scene = parse(region_with_palette_and_lists(
        "r",
        [0; 3],
        [32; 3],
        None,
        &[palette_entry("minecraft:air")],
        &[0; 1024],
        &RegionLists {
            entities: vec![compound_payload(entity)],
            ..Default::default()
        },
    ));
    let nav = crate::NavigationScene::new(&scene, materials, MeshLimits::default()).unwrap();
    let view = RenderOptions {
        width: 513,
        height: 513,
        supersample: 1,
        yaw,
        elevation,
        sphere_fit: true,
        render_bounds: Some(nav.rotation_bounds()),
        ..Default::default()
    };
    let mut session = match nav.open(&view) {
        Ok(s) => s,
        Err(e) if e.code == crate::RenderErrorCode::BackendUnavailable => return None,
        Err(e) => panic!("{e}"),
    };
    session.render_frame_no_readback(&view).unwrap();
    Some(session.readback_frame().unwrap().rgba)
}

#[cfg(feature = "gpu")]
#[test]
fn viewer_keeps_the_second_triangle_when_the_projection_folds() {
    let (_dir, materials) = glass_pack(128);
    for mode in ["fixed", "center"] {
        let mut entity = string("id", "minecraft:block_display");
        entity.extend(string("billboard", mode));
        entity.extend(double_list("Pos", &[16.; 3]));
        entity.extend(compound("block_state", &string("Name", "minecraft:stone")));
        // The projected corners round to the same side of the diagonal.
        entity.extend(float_list(
            "transformation",
            &[
                2.4390042, 5.493323, 0., -1.9184963, 2.4390044, 5.493324, 0., -1.9184965, 0., 1.,
                0., 0., 0., 0., 0., 1.,
            ],
        ));
        let Some(rgba) = viewer_frame(&materials, &entity, 0., 0.) else {
            return;
        };
        let covered = rgba.as_chunks::<4>().0.iter().filter(|p| p[3] != 0).count();
        assert!(covered > 0, "{mode}: the projected strip disappeared");
    }
}

#[cfg(feature = "gpu")]
#[test]
fn viewer_shades_the_billboard_diagonal_once() {
    let (_dir, materials) = glass_pack(128);
    for (mode, rotation) in [("center", [0., 0.]), ("fixed", [45., -30.])] {
        let mut transform = float_list("scale", &[8.; 3]);
        transform.extend(float_list("translation", &[-4.; 3]));
        let mut entity = glass_display(mode, [16.; 3], compound("transformation", &transform));
        entity.extend(float_list("Rotation", &rotation));
        let Some(rgba) = viewer_frame(&materials, &entity, 45., 30.) else {
            return;
        };
        for row in rgba.as_chunks::<{ 513 * 4 }>().0 {
            let alpha: Vec<_> = row.iter().skip(3).step_by(4).copied().collect();
            if let Some(first) = alpha.iter().position(|&a| a != 0) {
                let last = alpha.iter().rposition(|&a| a != 0).unwrap();
                assert!(
                    alpha[first..=last].iter().all(|&a| a == 128),
                    "{mode}: {:?}",
                    &alpha[first..=last]
                );
            }
        }
        assert_eq!(rgba[(256 * 513 + 256) * 4 + 3], 128);
    }
}
