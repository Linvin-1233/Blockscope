mod support;

use blockscope_entity_mesh::{PageBuilder, prepare_scene_mesh};
use blockscope_material::{AssetSource, EntityTexturePass, MaterialSet};
use blockscope_mesh::{BillboardMode, ColorBlockCatalog, NO_TEXTURE, RenderLayer, Rgba};
use blockscope_render::band::{BandLayout, BandRenderer, Rows};
use blockscope_render::dda::{DdaLimits, DdaRenderer};
use blockscope_render::{
    Background, Camera, LightingProfile, RenderBackend, RenderOptions, TextureFilter,
    render_mesh_with_textures,
};
use std::fs;
use support::*;

fn pack(root: &std::path::Path) -> MaterialSet {
    let dir = root.join("assets/minecraft/textures/entity/enderdragon");
    fs::create_dir_all(&dir).unwrap();
    for (name, pixels) in [
        ("dragon", [40, 60, 80, 255, 40, 60, 80, 255]),
        ("dragon_exploding", [180, 0, 0, 118, 180, 0, 0, 177]),
        ("dragon_eyes", [0, 0, 0, 0, 100, 0, 0, 128]),
    ] {
        let mut encoder = png::Encoder::new(
            fs::File::create(dir.join(format!("{name}.png"))).unwrap(),
            2,
            1,
        );
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut png = encoder.write_header().unwrap();
        png.write_image_data(&pixels).unwrap();
        png.finish().unwrap();
    }
    let mut assets = AssetSource::new();
    assets.add_dir(root).unwrap();
    MaterialSet::open(assets).unwrap()
}

#[test]
fn only_per_face_dragon_passes_light_the_visible_side_from_below() {
    let temp = tempfile::tempdir().unwrap();
    let assets = pack(temp.path());
    let blocks = ColorBlockCatalog::new().unwrap();
    let mut failures = Vec::new();
    for (version, ticks, per_face) in [
        (4440, 0, false),   // 1.21.8 no-cull
        (4554, 0, true),    // 1.21.9 no-cull
        (4671, 100, false), // 1.21.11 decal
        (4786, 0, true),    // 26.1 cutout
        (5023, 100, true),  // 26.3 dissolve
    ] {
        let scene = scene(version, ticks);
        let mut prepared = prepare_scene_mesh(
            &scene,
            Some(&assets),
            &Default::default(),
            Default::default(),
            None,
        )
        .unwrap();
        let textures = &prepared.textures;
        let mut builder = PageBuilder::new(Default::default());
        // Isolate one +Y surface per material: body with any death pass,
        // unlit eyes and an ordinary single-sided face in the same scene.
        let mut surface = |x: f64, texture, layer, u, shade, color: Rgba| {
            builder
                .push(
                    [0; 3],
                    [
                        [x - 0.1, 0.5, 0.25],
                        [x - 0.1, 0.5, 0.75],
                        [x + 0.1, 0.5, 0.75],
                        [x + 0.1, 0.5, 0.25],
                    ],
                    [0., 1., 0.],
                    [[u, 0.5]; 4],
                    texture,
                    color.to_array(),
                    layer,
                    shade,
                    BillboardMode::None,
                )
                .unwrap();
        };
        let mut seen = Vec::new();
        for quad in prepared.mesh.pages.iter().flat_map(|page| &page.quads) {
            let Some(pass) = textures.entity_texture_pass(quad.texture) else {
                continue;
            };
            if seen.contains(&quad.texture) {
                continue;
            }
            seen.push(quad.texture);
            let (x, u) = match pass {
                EntityTexturePass::DragonEyes { .. } => (0.5, 0.75),
                EntityTexturePass::DragonExplosion { .. } => (0.2, 0.75),
                _ => (0.2, 0.25),
            };
            surface(x, quad.texture, quad.layer, u, quad.shade, Rgba::WHITE);
        }
        surface(
            0.8,
            NO_TEXTURE,
            RenderLayer::Opaque,
            0.0,
            true,
            Rgba::rgb(15, 15, 15),
        );
        prepared.mesh.pages = builder.finish();
        let snapshot = blocks.snapshot(scene.regions[0].palette.iter().cloned());
        for elevation in [-85., 85.] {
            for lighting in [LightingProfile::SimpleAoV1, LightingProfile::FlatV1] {
                let options = RenderOptions {
                    width: 64,
                    height: 64,
                    supersample: 1,
                    backend: RenderBackend::Cpu,
                    yaw: 0.,
                    elevation,
                    lighting,
                    ..Default::default()
                };
                let camera = Camera::new(&scene.bounds, &options).unwrap();
                let cpu =
                    render_mesh_with_textures(&scene, &prepared.mesh, &options, textures).unwrap();
                let mut dda = Vec::new();
                DdaRenderer::new_with_supplement(
                    &scene,
                    &snapshot,
                    Some(textures),
                    &options,
                    DdaLimits::default(),
                    &prepared.mesh.pages,
                )
                .unwrap()
                .render(Rows::new(
                    BandLayout::new(&options, 16).unwrap(),
                    |data: &[u8]| {
                        dda.extend_from_slice(data);
                        Ok(())
                    },
                ))
                .unwrap();
                let below = elevation < 0.;
                let flat = lighting == LightingProfile::FlatV1;
                let body = if flat {
                    [40, 60, 80, 255]
                } else if below && per_face {
                    [22, 33, 44, 255]
                } else {
                    [37, 55, 73, 255]
                };
                let eyes = if below { [0; 4] } else { [100, 0, 0, 128] };
                let ordinary = if below {
                    [0; 4]
                } else if flat {
                    [15, 15, 15, 255]
                } else {
                    [14, 14, 14, 255]
                };
                for (name, image) in [("CPU", &cpu.rgba), ("DDA", &dda)] {
                    let pixels = [0.2, 0.5, 0.8].map(|x| {
                        let [x, y, _] = camera.project([x, 0.5, 0.5]);
                        image.as_chunks::<4>().0[y as usize * 64 + x as usize]
                    });
                    if pixels != [body, eyes, ordinary] {
                        failures.push((
                            name,
                            version,
                            ticks,
                            elevation,
                            lighting,
                            pixels,
                            [body, eyes, ordinary],
                        ));
                    }
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "version, ticks, view, actual and expected: {failures:?}"
    );
}

fn scene(version: i32, ticks: i32) -> blockscope_scene::Scene {
    let mut dragon = string("id", "minecraft:ender_dragon");
    dragon.extend(double_list("Pos", &[0.5; 3]));
    dragon.extend(int("DragonDeathTime", ticks));
    let region = region_with_palette_and_lists(
        "dragon",
        [0; 3],
        [1; 3],
        None,
        &[palette_entry("minecraft:air")],
        &[0],
        &RegionLists {
            entities: vec![compound_payload(&dragon)],
            ..Default::default()
        },
    );
    let bytes = litematic(
        7,
        None,
        version,
        &metadata("dragon", [1; 3], 1, 1, 0),
        &[region],
    );
    blockscope_core::LitematicFile::parse_bytes(&bytes, &Default::default(), &Default::default())
        .unwrap()
        .into_scene()
        .unwrap()
}

fn push_face(builder: &mut PageBuilder, z: f64, texture: u16, layer: RenderLayer, u: f32) {
    builder
        .push(
            [0; 3],
            [[0., 0., z], [1., 0., z], [1., 1., z], [0., 1., z]],
            [0., 0., 1.],
            [[u, 0.5]; 4],
            texture,
            Rgba::WHITE.to_array(),
            layer,
            false,
            BillboardMode::None,
        )
        .unwrap();
}

#[test]
fn dragon_filtered_thresholds_and_eye_blends_use_independent_depth_passes() {
    let temp = tempfile::tempdir().unwrap();
    let assets = pack(temp.path());
    let blocks = ColorBlockCatalog::new().unwrap();
    let background = Rgba::rgb(21, 30, 45);
    let mut options = RenderOptions {
        backend: RenderBackend::Cpu,
        background: Background::Solid(background),
        texture_filter: TextureFilter::Linear,
        width: 64,
        height: 64,
        yaw: 0.,
        elevation: 0.,
        supersample: 1,
        ..Default::default()
    };
    for (version, expected_eye) in [
        (3955, [140, 60, 80, 255]),
        (4080, [70, 30, 40, 255]),
        (5023, [70, 30, 40, 255]),
    ] {
        let scene = scene(version, 100);
        let mut prepared = prepare_scene_mesh(
            &scene,
            Some(&assets),
            &Default::default(),
            Default::default(),
            None,
        )
        .unwrap();
        let textures = &prepared.textures;
        let pass_quads: Vec<_> = prepared
            .mesh
            .pages
            .iter()
            .flat_map(|page| &page.quads)
            .filter_map(|quad| {
                textures
                    .entity_texture_pass(quad.texture)
                    .map(|pass| (quad.texture, pass))
            })
            .collect();
        let (body, eyes, explosion) = (
            pass_quads
                .iter()
                .find(|(_, pass)| {
                    matches!(
                        pass,
                        EntityTexturePass::DragonDecal | EntityTexturePass::DragonDissolve { .. }
                    )
                })
                .unwrap()
                .0,
            pass_quads
                .iter()
                .find(|(_, pass)| matches!(pass, EntityTexturePass::DragonEyes { .. }))
                .unwrap()
                .0,
            pass_quads
                .iter()
                .find(|(_, pass)| matches!(pass, EntityTexturePass::DragonExplosion { .. }))
                .map(|pair| pair.0),
        );
        if let Some(explosion) = explosion {
            assert_eq!(pass_quads.first().unwrap().0, explosion);
        }
        assert_eq!(explosion.is_some(), version < 4786);
        let mut pixel = |u, eye_depth, occluder| {
            let mut builder = PageBuilder::new(Default::default());
            if let Some(texture) = explosion {
                push_face(&mut builder, 0.5, texture, RenderLayer::Cutout, u);
            }
            push_face(&mut builder, 0.5, body, RenderLayer::Cutout, u);
            if let Some(depth) = eye_depth {
                push_face(&mut builder, depth, eyes, RenderLayer::Translucent, 0.75);
            }
            if occluder {
                push_face(&mut builder, 0.75, NO_TEXTURE, RenderLayer::Opaque, 0.0);
            }
            prepared.mesh.pages = builder.finish();
            options.force_streaming = false;
            let render = |o: &RenderOptions| {
                render_mesh_with_textures(&scene, &prepared.mesh, o, textures).unwrap()
            };
            let table = render(&options);
            options.force_streaming = true;
            assert_eq!(table.rgba, render(&options).rgba);
            let layout = BandLayout::new(&options, 17).unwrap();
            let mut band_image = Vec::new();
            let mut band =
                BandRenderer::with_budgets(&scene, &options, Some(textures), 17, 0, 0).unwrap();
            band.render_pages(&prepared.mesh.pages).unwrap();
            band.finish(Rows::new(layout, |data: &[u8]| {
                band_image.extend_from_slice(data);
                Ok(())
            }))
            .unwrap();
            let mut dda_image = Vec::new();
            let snapshot = blocks.snapshot(
                scene
                    .regions
                    .iter()
                    .flat_map(|region| region.palette.iter().cloned()),
            );
            DdaRenderer::new_with_supplement(
                &scene,
                &snapshot,
                Some(textures),
                &options,
                DdaLimits::default(),
                &prepared.mesh.pages,
            )
            .unwrap()
            .render(Rows::new(layout, |data: &[u8]| {
                dda_image.extend_from_slice(data);
                Ok(())
            }))
            .unwrap();
            assert_eq!(table.rgba, band_image);
            assert_eq!(table.rgba, dda_image);
            table.rgba.as_chunks::<4>().0[32 * 64 + 32]
        };
        // 118 and 177 give 132.75 at u=.375. A mask baked before filtering
        // would keep the 26.x fragment there (it would have coverage .75).
        let keep = if version >= 4786 { 0.25 } else { 0.375 };
        let discard = if version >= 4786 { 0.375 } else { 0.25 };
        assert_eq!(pixel(keep, None, false), [40, 60, 80, 255], "{version}");
        assert_eq!(
            pixel(discard, None, false),
            background.to_array(),
            "{version}"
        );
        assert_eq!(pixel(keep, Some(0.5), false), expected_eye, "{version}");
        assert_eq!(
            pixel(keep, Some(0.375), false),
            [40, 60, 80, 255],
            "{version}"
        );
        assert_eq!(
            pixel(keep, Some(0.5), true),
            Rgba::WHITE.to_array(),
            "{version}"
        );
    }
}
