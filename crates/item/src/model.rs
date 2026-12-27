use crate::ItemMeshKind;
use crate::property::ItemProperty;
use crate::special::SpecialItemModel;
use crate::transform::Transform;
use crate::trim_textures::TrimTextures;
use blockscope_material::{
    AssetSource, GuiLight, ItemTransforms, ModelChain, TextureSet, resolve_texture,
};
use blockscope_mesh::{FaceDirection, ModelQuad, NO_TEXTURE, RenderLayer, Rgba};
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub enum ItemModel {
    Geometry(GeometryModel),
    Composite(CompositeModel),
    LegacySelect(LegacySelectModel),
    Select(SelectModel),
    Range(RangeModel),
    Condition(ConditionModel),
    Special(SpecialItemModel),
    Empty,
    Missing,
}

#[derive(Debug, Clone)]
pub struct GeometryModel {
    pub quads: Vec<ModelQuad>,
    pub display: ItemTransforms,
    pub gui_light: GuiLight,
    pub kind: ItemMeshKind,
    pub transformation: Transform,
}

#[derive(Debug, Clone)]
pub struct CompositeModel {
    pub children: Vec<ItemModel>,
    pub transformation: Transform,
}

#[derive(Debug, Clone)]
pub struct LegacySelectModel {
    pub base: Box<ItemModel>,
    pub overrides: Vec<LegacyOverride>,
}

#[derive(Debug, Clone)]
pub struct LegacyOverride {
    pub predicate: BTreeMap<String, f32>,
    pub model: Box<ItemModel>,
}

#[derive(Debug, Clone)]
pub struct SelectModel {
    pub property: ItemProperty,
    pub cases: Vec<SelectCase>,
    pub fallback: Option<Box<ItemModel>>,
    pub transformation: Transform,
}

#[derive(Debug, Clone)]
pub struct SelectCase {
    pub when: Vec<String>,
    pub model: Box<ItemModel>,
}

#[derive(Debug, Clone)]
pub struct RangeModel {
    pub property: ItemProperty,
    pub scale: f32,
    pub entries: Vec<RangeEntry>,
    pub fallback: Option<Box<ItemModel>>,
    pub transformation: Transform,
}

#[derive(Debug, Clone)]
pub struct RangeEntry {
    pub threshold: f32,
    pub model: Box<ItemModel>,
}

#[derive(Debug, Clone)]
pub struct ConditionModel {
    pub property: ItemProperty,
    pub on_true: Box<ItemModel>,
    pub on_false: Box<ItemModel>,
    pub transformation: Transform,
}

/// Build `builtin/generated` geometry from layer0..layer4.
pub fn build_generated(
    chain: &ModelChain,
    source: &AssetSource,
    textures: &mut TextureSet,
    tint: impl FnMut(Option<i32>) -> Rgba,
) -> Option<Vec<ModelQuad>> {
    build_generated_with_trims(chain, source, textures, &mut TrimTextures::default(), tint)
}

pub(crate) fn build_generated_with_trims(
    chain: &ModelChain,
    source: &AssetSource,
    textures: &mut TextureSet,
    trims: &mut TrimTextures,
    mut tint: impl FnMut(Option<i32>) -> Rgba,
) -> Option<Vec<ModelQuad>> {
    let mut quads = Vec::new();
    for (layer, name) in ["layer0", "layer1", "layer2", "layer3", "layer4"]
        .iter()
        .enumerate()
    {
        let Some(texture) = resolve_texture(&format!("#{name}"), &chain.textures) else {
            continue;
        };
        let texture_id = trims
            .load(source, textures, &texture.path)
            .unwrap_or(NO_TEXTURE);
        let missing = texture_id == NO_TEXTURE;
        let (width, height, mask) = match textures.get(texture_id) {
            Some(image) if image.width > 0 && image.height > 0 => {
                let width = image.width as usize;
                let height = image.height as usize;
                let mask = (0..width * height)
                    .map(|index| image.rgba[index * 4 + 3] > 0)
                    .collect::<Vec<_>>();
                (width, height, mask)
            }
            _ => (16, 16, vec![true; 16 * 16]),
        };
        if !mask.iter().any(|value| *value) {
            continue;
        }

        let tint = if missing {
            Rgba::rgb(0x9E, 0x9E, 0x9E)
        } else {
            tint(Some(layer as i32))
        };
        let layer_type = textures
            .get(texture_id)
            .map(render_layer)
            .unwrap_or(RenderLayer::Opaque);
        let offset = layer as f32 * 0.001;
        build_generated_layer(
            &mut quads, texture_id, width, height, &mask, offset, tint, layer_type,
        );
    }

    (!quads.is_empty()).then_some(quads)
}

#[allow(clippy::too_many_arguments)]
fn build_generated_layer(
    quads: &mut Vec<ModelQuad>,
    texture: u16,
    width: usize,
    height: usize,
    mask: &[bool],
    offset: f32,
    tint: Rgba,
    layer: RenderLayer,
) {
    let scale_x = 16.0 / width as f32;
    let scale_y = 16.0 / height as f32;
    let z_back = 7.5 - offset;
    let z_front = 8.5 + offset;

    push_quad(
        quads,
        [
            [0.0, 0.0, z_front],
            [16.0, 0.0, z_front],
            [16.0, 16.0, z_front],
            [0.0, 16.0, z_front],
        ],
        [0.0, 0.0, 1.0],
        FaceDirection::South,
        [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
        texture,
        tint,
        layer,
    );
    push_quad(
        quads,
        [
            [0.0, 0.0, z_back],
            [0.0, 16.0, z_back],
            [16.0, 16.0, z_back],
            [16.0, 0.0, z_back],
        ],
        [0.0, 0.0, -1.0],
        FaceDirection::North,
        [[1.0, 1.0], [1.0, 0.0], [0.0, 0.0], [0.0, 1.0]],
        texture,
        tint,
        layer,
    );

    for x in 0..width {
        let mut y = 0;
        while y < height {
            if !opaque(mask, width, height, x as isize, y as isize)
                || opaque(mask, width, height, x as isize - 1, y as isize)
            {
                y += 1;
                continue;
            }
            let start = y;
            while y < height
                && opaque(mask, width, height, x as isize, y as isize)
                && !opaque(mask, width, height, x as isize - 1, y as isize)
            {
                y += 1;
            }
            let (y_top, y_bottom) = model_y(start, y, scale_y);
            let x0 = x as f32 * scale_x;
            let u = (x as f32 + 0.5) / width as f32;
            let (v0, v1) = pixel_v(start, y, height);
            push_quad(
                quads,
                [
                    [x0, y_bottom, z_front],
                    [x0, y_top, z_front],
                    [x0, y_top, z_back],
                    [x0, y_bottom, z_back],
                ],
                [-1.0, 0.0, 0.0],
                FaceDirection::West,
                [[u, v1], [u, v0], [u, v0], [u, v1]],
                texture,
                tint,
                layer,
            );
        }
    }

    for x in 0..width {
        let mut y = 0;
        while y < height {
            if !opaque(mask, width, height, x as isize, y as isize)
                || opaque(mask, width, height, x as isize + 1, y as isize)
            {
                y += 1;
                continue;
            }
            let start = y;
            while y < height
                && opaque(mask, width, height, x as isize, y as isize)
                && !opaque(mask, width, height, x as isize + 1, y as isize)
            {
                y += 1;
            }
            let (y_top, y_bottom) = model_y(start, y, scale_y);
            let x1 = (x + 1) as f32 * scale_x;
            let u = (x as f32 + 0.5) / width as f32;
            let (v0, v1) = pixel_v(start, y, height);
            push_quad(
                quads,
                [
                    [x1, y_bottom, z_back],
                    [x1, y_top, z_back],
                    [x1, y_top, z_front],
                    [x1, y_bottom, z_front],
                ],
                [1.0, 0.0, 0.0],
                FaceDirection::East,
                [[u, v1], [u, v0], [u, v0], [u, v1]],
                texture,
                tint,
                layer,
            );
        }
    }

    for y in 0..height {
        let mut x = 0;
        while x < width {
            if !opaque(mask, width, height, x as isize, y as isize)
                || opaque(mask, width, height, x as isize, y as isize - 1)
            {
                x += 1;
                continue;
            }
            let start = x;
            while x < width
                && opaque(mask, width, height, x as isize, y as isize)
                && !opaque(mask, width, height, x as isize, y as isize - 1)
            {
                x += 1;
            }
            let (y_top, _) = model_y(y, y + 1, scale_y);
            let x0 = start as f32 * scale_x;
            let x1 = x as f32 * scale_x;
            let v = (y as f32 + 0.5) / height as f32;
            let (u0, u1) = pixel_u(start, x, width);
            push_quad(
                quads,
                [
                    [x0, y_top, z_front],
                    [x1, y_top, z_front],
                    [x1, y_top, z_back],
                    [x0, y_top, z_back],
                ],
                [0.0, 1.0, 0.0],
                FaceDirection::Up,
                [[u0, v], [u1, v], [u1, v], [u0, v]],
                texture,
                tint,
                layer,
            );
        }
    }

    for y in 0..height {
        let mut x = 0;
        while x < width {
            if !opaque(mask, width, height, x as isize, y as isize)
                || opaque(mask, width, height, x as isize, y as isize + 1)
            {
                x += 1;
                continue;
            }
            let start = x;
            while x < width
                && opaque(mask, width, height, x as isize, y as isize)
                && !opaque(mask, width, height, x as isize, y as isize + 1)
            {
                x += 1;
            }
            let (_, y_bottom) = model_y(y, y + 1, scale_y);
            let x0 = start as f32 * scale_x;
            let x1 = x as f32 * scale_x;
            let v = (y as f32 + 0.5) / height as f32;
            let (u0, u1) = pixel_u(start, x, width);
            push_quad(
                quads,
                [
                    [x0, y_bottom, z_back],
                    [x1, y_bottom, z_back],
                    [x1, y_bottom, z_front],
                    [x0, y_bottom, z_front],
                ],
                [0.0, -1.0, 0.0],
                FaceDirection::Down,
                [[u0, v], [u1, v], [u1, v], [u0, v]],
                texture,
                tint,
                layer,
            );
        }
    }
}

fn opaque(mask: &[bool], width: usize, height: usize, x: isize, y: isize) -> bool {
    if x < 0 || y < 0 || x >= width as isize || y >= height as isize {
        return false;
    }
    mask[y as usize * width + x as usize]
}

fn model_y(start: usize, end: usize, scale_y: f32) -> (f32, f32) {
    (16.0 - start as f32 * scale_y, 16.0 - end as f32 * scale_y)
}

fn pixel_v(start: usize, end: usize, height: usize) -> (f32, f32) {
    let height = height as f32;
    ((start as f32 + 0.5) / height, (end as f32 - 0.5) / height)
}

fn pixel_u(start: usize, end: usize, width: usize) -> (f32, f32) {
    let width = width as f32;
    ((start as f32 + 0.5) / width, (end as f32 - 0.5) / width)
}

fn render_layer(texture: &blockscope_material::Texture) -> RenderLayer {
    let mut translucent = false;
    let mut cutout = false;
    for pixel in texture.rgba.as_chunks::<4>().0 {
        let alpha = pixel[3];
        cutout |= alpha == 0;
        translucent |= alpha > 0 && alpha < 255;
    }
    if translucent {
        RenderLayer::Translucent
    } else if cutout {
        RenderLayer::Cutout
    } else {
        RenderLayer::Opaque
    }
}

#[allow(clippy::too_many_arguments)]
fn push_quad(
    quads: &mut Vec<ModelQuad>,
    vertices: [[f32; 3]; 4],
    normal: [f32; 3],
    face: FaceDirection,
    uv: [[f32; 2]; 4],
    texture: u16,
    tint: Rgba,
    layer: RenderLayer,
) {
    quads.push(ModelQuad {
        vertices,
        normal,
        face,
        cullface: None,
        uv,
        texture,
        tint,
        layer: Some(layer),
        shade: false,
    });
}

/// Build cuboid item geometry from the shared material model chain.
pub fn build_cuboid(
    chain: &ModelChain,
    source: &AssetSource,
    textures: &mut TextureSet,
    tint: impl FnMut(Option<i32>) -> Rgba,
) -> Option<Vec<ModelQuad>> {
    blockscope_material::build_item_quads(chain, source, textures, tint)
}
