use super::*;
use blockscope_nbt::{NbtList, NbtTagType, NbtValue};
use blockscope_scene::Region;

fn frame(r: Region, axial: bool) -> Option<Vec<u8>> {
    if PageResidencySession::warm_up_gpu().is_err() {
        return None;
    }
    let pack = tempfile::tempdir().unwrap();
    support::pack(pack.path());
    let assets = pack.path().join("assets/minecraft");
    for (name, rgba) in [
        ("red_stained_glass", [80, 0, 0, 98]),
        ("blue_stained_glass", [0, 0, 80, 98]),
        ("purple_stained_glass", [80, 0, 80, 98]),
        ("gold_block", [255, 255, 0, 255]),
    ] {
        std::fs::write(
            assets.join(format!("blockstates/{name}.json")),
            format!(r#"{{"variants":{{"":{{"model":"block/{name}"}}}}}}"#),
        )
        .unwrap();
        std::fs::write(
            assets.join(format!("models/block/{name}.json")),
            format!(r#"{{"parent":"block/cube_all","textures":{{"all":"block/{name}"}}}}"#),
        )
        .unwrap();
        let path = assets.join(format!("textures/block/{name}.png"));
        let mut png = png::Encoder::new(std::fs::File::create(path).unwrap(), 16, 16);
        png.set_color(png::ColorType::Rgba);
        png.write_header()
            .unwrap()
            .write_image_data(&rgba.repeat(256))
            .unwrap();
    }
    std::fs::write(
        assets.join("models/block/purple_stained_glass.json"),
        r##"{"textures":{"all":"block/purple_stained_glass"},"elements":[
            {"from":[-4,0,0],"to":[20,16,16],"faces":{
                "south":{"uv":[0,0,16,16],"texture":"#all"},
                "north":{"uv":[0,0,16,16],"texture":"#all"}}}]}"##,
    )
    .unwrap();
    let mut source = AssetSource::new();
    source.add_dir(pack.path()).unwrap();
    let materials = MaterialSet::open(source).unwrap();
    let world = scene(vec![r]);
    let nav = NavigationScene::new(&world, &materials, MeshLimits::default()).unwrap();
    let view = RenderOptions {
        width: 256,
        height: 256,
        supersample: 1,
        lighting: blockscope_render::LightingProfile::FlatV1,
        yaw: if axial { 0. } else { 45. },
        elevation: if axial { 0. } else { 30. },
        sphere_fit: true,
        render_bounds: Some(nav.rotation_bounds()),
        ..Default::default()
    };
    let mut session = nav.open(&view).unwrap();
    session.render_frame_no_readback(&view).unwrap();
    Some(session.readback_frame().unwrap().rgba)
}

#[test]
fn opaque_display_hides_oversized_glass_without_reordering_foreground_panes() {
    let render = |hidden| {
        let mut cells = [0; 100];
        cells[27] = hidden;
        let mut r = region(
            "panes",
            [0; 3],
            [5, 4, 5],
            &["minecraft:air", "minecraft:purple_stained_glass"],
            &cells,
        );
        for (name, pos, scale) in [
            ("minecraft:stone", [1.25, 0.5, 1.05], [2., 2., 0.1]),
            (
                "minecraft:red_stained_glass",
                [1.5, 1., 1.5],
                [1., 1., 0.05],
            ),
            (
                "minecraft:blue_stained_glass",
                [1.75, 1., 1.7],
                [1., 1., 0.05],
            ),
        ] {
            let mut e = display(name, 1.);
            e.local_pos = pos;
            let mut t = blockscope_nbt::NbtCompound::default();
            t.insert(
                "scale".into(),
                NbtValue::List(NbtList::new(
                    NbtTagType::Float,
                    scale.into_iter().map(NbtValue::Float).collect(),
                )),
            );
            e.data
                .insert("transformation".into(), NbtValue::Compound(t));
            r.entities.push(e);
        }
        frame(r, false)
    };
    let Some(reference) = render(0) else { return };
    let image = render(1).unwrap();
    let changed = image
        .as_chunks::<4>()
        .0
        .iter()
        .zip(reference.as_chunks::<4>().0)
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(changed, 0, "hidden glass changed foreground pixels");
}

#[test]
fn separated_large_displays_keep_blue_in_front_across_the_diagonal() {
    let mut r = region("panes", [0; 3], [5, 5, 3], &["minecraft:air"], &[0; 75]);
    for (name, pos) in [
        ("minecraft:red_stained_glass", [0.; 3]),
        ("minecraft:blue_stained_glass", [0.25, 0., 0.2]),
    ] {
        let mut e = display(name, 2.);
        e.local_pos = pos;
        let mut t = blockscope_nbt::NbtCompound::default();
        t.insert(
            "scale".into(),
            NbtValue::List(NbtList::new(
                NbtTagType::Float,
                vec![
                    NbtValue::Float(2.),
                    NbtValue::Float(2.),
                    NbtValue::Float(0.1),
                ],
            )),
        );
        e.data
            .insert("transformation".into(), NbtValue::Compound(t));
        r.entities.push(e);
    }
    let Some(image) = frame(r, false) else { return };
    let mut overlap = 0;
    for p in image
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[0] > 0 && p[2] > 0)
    {
        assert!(p[2] > p[0], "red in front: {p:?}");
        overlap += 1;
    }
    assert!(overlap > 100);
}

#[test]
fn coincident_large_glass_display_blends_over_the_block() {
    let mut r = region(
        "tie",
        [0; 3],
        [2; 3],
        &["minecraft:air", "minecraft:red_stained_glass"],
        &[0, 0, 0, 0, 0, 0, 0, 1],
    );
    let mut blue = display("minecraft:blue_stained_glass", 2.);
    blue.local_pos = [0.; 3];
    r.entities.push(blue);
    let Some(image) = frame(r, false) else { return };
    let mut overlap = 0;
    for p in image.as_chunks::<4>().0.iter().filter(|p| p[0] > 0) {
        assert!(p[2] > p[0], "block blended over display: {p:?}");
        overlap += 1;
    }
    assert!(overlap > 100);
}

#[test]
fn opaque_display_beside_glass_preserves_the_seventeenth_layer() {
    let cells: Vec<_> = (0..17).flat_map(|z| [1 + z % 2, 0]).collect();
    let mut r = region(
        "stack",
        [0; 3],
        [2, 1, 17],
        &[
            "minecraft:air",
            "minecraft:red_stained_glass",
            "minecraft:blue_stained_glass",
        ],
        &cells,
    );
    let Some(reference) = frame(r.clone(), true) else {
        return;
    };
    let mut e = display("minecraft:stone", 1.);
    e.local_pos = [1., 0., 1.];
    r.entities.push(e);
    let image = frame(r, true).unwrap();
    // At alpha 98/255 the last red sheet takes 49.493 to 49.507.
    let i = 4 * (128 * 256 + 122);
    assert_eq!(reference[i], 50);
    assert_eq!(image[i], reference[i]);
}

#[test]
fn glass_block_does_not_tint_a_coincident_opaque_display() {
    let mut r = region(
        "coincident",
        [0; 3],
        [2; 3],
        &["minecraft:air", "minecraft:red_stained_glass"],
        &[1, 0, 0, 0, 0, 0, 0, 0],
    );
    r.entities.push(display("minecraft:gold_block", 1.));
    let Some(image) = frame(r, false) else { return };
    let mut visible = 0;
    for pixel in image.as_chunks::<4>().0.iter().filter(|p| p[3] != 0) {
        assert_eq!(*pixel, [255, 255, 0, 255]);
        visible += 1;
    }
    assert!(visible > 100);
}

#[test]
fn coincident_display_leaves_the_first_submitted_block_visible() {
    let mut r = region(
        "tie",
        [0; 3],
        [2; 3],
        &["minecraft:air", "minecraft:stone"],
        &[1, 0, 0, 0, 0, 0, 0, 0],
    );
    let Some(reference) = frame(r.clone(), false) else {
        return;
    };
    r.entities.push(display("minecraft:gold_block", 1.));
    let image = frame(r, false).unwrap();
    let gold = image
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[..3] == [255, 255, 0])
        .count();
    assert_eq!(gold, 0);
    assert!(image == reference);
}
