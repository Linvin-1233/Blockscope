use super::*;
use crate::Background;
use crate::band::{BandLayout, Rows};
use crate::dda::{DdaLimits, DdaRenderer};
use blockscope_material::{AssetSource, EntityMaterialSet, EntityTexturePass, TextureSet};
use blockscope_mesh::{MeshPage, NO_TEXTURE, Quad, RenderLayer, Vertex, encode_uv};
use blockscope_scene::Entity;

const SIZE: usize = 64;
const RED: [u8; 4] = [255, 0, 0, 128];
const BLUE: [u8; 4] = [0, 0, 255, 128];
const RED_IN_FRONT: [u8; 4] = [170, 0, 85, 192];
const BLUE_IN_FRONT: [u8; 4] = [85, 0, 170, 192];

fn eye_material() -> (TextureSet, u16) {
    let pack = tempfile::tempdir().unwrap();
    let dir = pack
        .path()
        .join("assets/minecraft/textures/entity/enderdragon");
    std::fs::create_dir_all(&dir).unwrap();
    let mut png = png::Encoder::new(
        std::fs::File::create(dir.join("dragon_eyes.png")).unwrap(),
        2,
        1,
    );
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    let mut writer = png.write_header().unwrap();
    writer.write_image_data(&[RED, BLUE].concat()).unwrap();
    writer.finish().unwrap();

    let mut assets = AssetSource::new();
    assets.add_dir(pack.path()).unwrap();
    let materials = EntityMaterialSet::open(assets).unwrap();
    let material = materials.resolve(
        &Entity {
            id: "minecraft:ender_dragon".into(),
            local_pos: [0.5; 3],
            rotation: [0.; 2],
            motion: None,
            data: Default::default(),
        },
        4080,
    );
    let textures = materials.textures();
    let eye = material.textures[1].texture.unwrap();
    assert_eq!(
        textures.entity_texture_pass(eye),
        Some(EntityTexturePass::DragonEyes { additive: false })
    );
    (textures.clone(), eye)
}

fn face(z: [f32; 2], texture: u16, u: f32, color: [u8; 4]) -> MeshPage {
    let mut page = MeshPage {
        origin: [0; 3],
        quads: vec![],
        float_positions: vec![],
        float_normals: vec![],
        instances: vec![],
    };
    page.quads.push(Quad::new(
        [
            [0., 0., z[0]],
            [1., 0., z[1]],
            [1., 1., z[1]],
            [0., 1., z[0]],
        ]
        .map(|position| Vertex {
            position,
            uv: encode_uv([u, 0.5]),
        }),
        [z[0] - z[1], 0., 1.],
        color,
        [3; 4],
        texture,
        RenderLayer::Translucent,
        false,
        &mut page.float_positions,
        &mut page.float_normals,
    ));
    page
}

fn render_faces(textures: &TextureSet, pages: &[MeshPage]) -> Vec<u8> {
    let mut air = region("air", [0; 3], [1; 3], &["minecraft:air"], &[0]);
    air.data_version = 4080;
    let options = RenderOptions {
        width: SIZE as u32,
        height: SIZE as u32,
        padding: 0.,
        yaw: 0.,
        elevation: 0.,
        background: Background::Transparent,
        ..options()
    };
    let mut rgba = Vec::new();
    DdaRenderer::new_with_supplement(
        &scene(vec![air]),
        &ColorBlockCatalog::default(),
        Some(textures),
        &options,
        DdaLimits::default(),
        pages,
    )
    .unwrap()
    .render(Rows::new(
        BandLayout::new(&options, 16).unwrap(),
        |band: &[u8]| {
            rgba.extend_from_slice(band);
            Ok(())
        },
    ))
    .unwrap();
    rgba
}

#[test]
fn eyes_and_parallel_translucent_faces_keep_order_across_the_image() {
    let (textures, eye) = eye_material();
    let blue = face([0.1875, 0.6875], NO_TEXTURE, 0., BLUE);
    for texture in [NO_TEXTURE, eye] {
        let red = face([0.25, 0.75], texture, 0.25, RED);
        let rgba = render_faces(&textures, &[red, blue.clone()]);
        let wrong = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|&&pixel| pixel != RED_IN_FRONT)
            .count();
        assert_eq!(
            wrong,
            0,
            "texture {texture}: wrong pixels out of {}",
            SIZE * SIZE
        );
    }
}

#[test]
fn eyes_and_crossing_translucent_faces_swap_order_at_the_intersection() {
    let (textures, eye) = eye_material();
    let red = face([0.25, 0.75], eye, 0.25, RED);
    let blue = face([0.375, 0.625], NO_TEXTURE, 0., BLUE);
    let rgba = render_faces(&textures, &[red, blue]);
    for (x, expected) in [(0, BLUE_IN_FRONT), (SIZE / 2, RED_IN_FRONT)] {
        let wrong = rgba
            .as_chunks::<4>()
            .0
            .as_chunks::<SIZE>()
            .0
            .iter()
            .flat_map(|row| &row[x..x + SIZE / 2])
            .filter(|&&pixel| pixel != expected)
            .count();
        assert_eq!(wrong, 0, "wrong pixels in half starting at x={x}");
    }
}

#[test]
fn overlapping_eyes_keep_depth_and_submission_order() {
    let (textures, eye) = eye_material();
    let red = face([0.75; 2], eye, 0.25, RED);
    let blue = |z| face([z; 2], eye, 0.75, BLUE);
    for (pages, expected) in [
        ([red.clone(), blue(0.5)], RED_IN_FRONT),
        ([blue(0.75), red.clone()], RED_IN_FRONT),
        ([red, blue(0.75)], BLUE_IN_FRONT),
    ] {
        let rgba = render_faces(&textures, &pages);
        assert!(
            rgba.as_chunks::<4>()
                .0
                .iter()
                .all(|&pixel| pixel == expected)
        );
    }
}
