use crate::quad::EntityQuad;
use blockscope_mesh::{NO_TEXTURE, Rgba, SignGeometry};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::{Region, Scene};
use blockscope_text::{TextComponent, TextOptions, TextRenderer, TextSnapshot, TextStyle};
use std::collections::BTreeSet;

fn has_standard_lines(data: &NbtCompound) -> bool {
    data.get("front_text").is_some()
        || data.get("back_text").is_some()
        || data.get("Text1").is_some()
}

pub(crate) fn sign_at(region: &Region, position: [u32; 3]) -> Option<SignGeometry> {
    let [x, y, z] = position;
    let [w, h, d] = region.size;
    if x >= w || y >= h || z >= d {
        return None;
    }
    let index = u64::from(x) + u64::from(w) * (u64::from(z) + u64::from(d) * u64::from(y));
    let state = region.palette.get(region.states.get(index) as usize)?;
    SignGeometry::from_state(state)
}

/// A legacy sign can omit Text1 while retaining a later line. Only inspect
/// block geometry for these records, since unrelated NBT can also use Text2.
pub fn has_sign_text(scene: &Scene) -> bool {
    scene.regions.iter().any(|region| {
        region.block_entities.iter().any(|b| {
            has_standard_lines(&b.data)
                || (["Text2", "Text3", "Text4"]
                    .iter()
                    .any(|k| b.data.get(k).is_some())
                    && sign_at(region, b.local_pos).is_some())
        })
    })
}

#[cfg(test)]
mod tests;

pub(crate) fn collect_component_fonts(c: &TextComponent, ids: &mut BTreeSet<String>) {
    ids.insert(c.style.font.clone());
    for child in &c.extra {
        collect_component_fonts(child, ids);
    }
}

pub fn prepare_sign_fonts(scene: &Scene, renderer: &mut TextRenderer) {
    let mut ids = BTreeSet::new();
    for r in &scene.regions {
        for b in &r.block_entities {
            for back in [false, true] {
                for component in components(&b.data, back).0 {
                    collect_component_fonts(&component, &mut ids);
                }
            }
        }
    }
    for component in crate::block_entity::collect_block_entity_text_components(scene) {
        collect_component_fonts(&component, &mut ids);
    }
    for id in ids {
        let _ = renderer.load_font(&id);
    }
}

fn components(data: &NbtCompound, back: bool) -> (Vec<TextComponent>, bool, u32) {
    components_with_reads(data, back, |_| {})
}

pub(crate) fn components_with_reads(
    data: &NbtCompound,
    back: bool,
    mut read: impl FnMut(std::fmt::Arguments<'_>),
) -> (Vec<TextComponent>, bool, u32) {
    let key = if back { "back_text" } else { "front_text" };
    let side = match data.get(key) {
        Some(NbtValue::Compound(side)) => Some(side),
        _ => None,
    };
    if back && side.is_none() {
        return (Vec::new(), false, 0);
    }
    let (fields, color, glow) = if let Some(side) = side {
        (side, "color", "has_glowing_text")
    } else {
        (data, "Color", "GlowingText")
    };
    let mut field = |name: &str| {
        if side.is_some() {
            read(format_args!("{key}.{name}"));
        } else {
            read(format_args!("{name}"));
        }
    };
    let name = match fields.get(color) {
        Some(NbtValue::String(name)) => {
            field(color);
            name.as_str()
        }
        _ => "black",
    };
    let glowing = match fields.get(glow) {
        Some(value @ (NbtValue::Byte(_) | NbtValue::Int(_))) => {
            field(glow);
            matches!(value, NbtValue::Byte(1) | NbtValue::Int(1))
        }
        _ => false,
    };
    let rgb = dye_text_color(name);
    let c = rgb_color(rgb);
    let dark = if name == "black" && glowing {
        0xF0EBCC
    } else {
        ((u32::from(c.r) * 2 / 5) << 16)
            | ((u32::from(c.g) * 2 / 5) << 8)
            | (u32::from(c.b) * 2 / 5)
    };
    let style = TextStyle {
        color: rgb_color(if glowing { rgb } else { dark }),
        ..Default::default()
    };
    let empty = NbtValue::String(String::new());
    let values: Vec<_> = if let Some(side) = side {
        match side.get("messages") {
            Some(NbtValue::List(list)) => list.values.iter().take(4).map(Some).collect(),
            _ => Vec::new(),
        }
    } else {
        (1..=4).map(|i| data.get(&format!("Text{i}"))).collect()
    };
    (
        values
            .into_iter()
            .enumerate()
            .map(|(i, v)| {
                let component = TextComponent::from_nbt_with_style(v.unwrap_or(&empty), &style);
                if matches!(v, Some(NbtValue::String(_))) {
                    if side.is_some() {
                        read(format_args!("{key}.messages[{i}]"));
                    } else {
                        read(format_args!("Text{}", i + 1));
                    }
                }
                component
            })
            .collect(),
        glowing,
        dark,
    )
}

fn rgb_color(rgb: u32) -> Rgba {
    Rgba::rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}
fn dye_text_color(name: &str) -> u32 {
    match name {
        "white" => 0xFFFFFF,
        "orange" => 0xFF681F,
        "magenta" => 0xFF00FF,
        "light_blue" => 0x9AC0CD,
        "yellow" => 0xFFFF00,
        "lime" => 0xBFFF00,
        "pink" => 0xFF69B4,
        "gray" => 0x808080,
        "light_gray" => 0xD3D3D3,
        "cyan" => 0x00FFFF,
        "purple" => 0xA020F0,
        "blue" => 0x0000FF,
        "brown" => 0x8B4513,
        "green" => 0x00FF00,
        "red" => 0xFF0000,
        _ => 0,
    }
}

pub(crate) struct SignOutput {
    pub quads: Vec<EntityQuad>,
    pub missing_resources: bool,
}

pub(crate) fn sign_quads(
    geometry: SignGeometry,
    data: &NbtCompound,
    text: &TextSnapshot,
    offset: u16,
) -> SignOutput {
    let mut result = Vec::new();
    let resources = text.diagnostics();
    let mut missing_resources = false;
    for back in [false, true] {
        let (lines, glowing, dark) = components(data, back);
        for (row, line) in lines.iter().enumerate() {
            let layout = text.layout_first_line(
                line,
                &TextOptions {
                    line_width: if geometry.hanging { 60.0 } else { 90.0 },
                    ..Default::default()
                },
            );
            missing_resources |= layout.diagnostics.missing_glyphs > 0
                || layout.diagnostics.font_errors > 0
                || layout.diagnostics.missing_textures > 0
                || (!layout.quads.is_empty()
                    && (resources.font_errors > 0
                        || resources.missing_textures > 0
                        || resources.unsupported_providers > 0));
            let width = layout.lines.first().map_or(0.0, |l| l.width);
            // A sign displays only the first wrapped fragment of each saved line.
            for quad in &layout.quads {
                let order = [3, 2, 1, 0];
                let make = |dx: f32, dy: f32, depth: f32, color: Rgba| {
                    let positions = order.map(|i| {
                        let [x, y] = quad.vertices[i];
                        let (x, y, z) = if geometry.hanging {
                            (
                                (x - width / 2.0 + dx) * 0.225,
                                -5.12 - (y + row as f32 * 9.0 - 18.0 + dy) * 0.225,
                                1.168 + depth,
                            )
                        } else {
                            (
                                (x - width / 2.0 + dx) / 6.0,
                                16.0 / 3.0 - (y + row as f32 * 10.0 - 20.0 + dy) / 6.0,
                                16.0 * 0.046666667 + depth,
                            )
                        };
                        geometry
                            .transform_point([
                                if back { -x } else { x },
                                y,
                                if back { -z } else { z },
                            ])
                            .map(|v| f64::from(v) / 16.0)
                    });
                    EntityQuad::new(
                        positions,
                        geometry
                            .model_normal([0.0, 0.0, if back { 1.0 } else { -1.0 }])
                            .map(f64::from),
                        order.map(|i| quad.uv[i]),
                        quad.texture.checked_add(offset).unwrap_or(NO_TEXTURE),
                        color,
                        quad.layer,
                        false,
                    )
                };
                if glowing {
                    for (x, y) in [
                        (-1., -1.),
                        (-1., 0.),
                        (-1., 1.),
                        (0., -1.),
                        (0., 1.),
                        (1., -1.),
                        (1., 0.),
                        (1., 1.),
                    ] {
                        result.push(make(x, y, -0.002, rgb_color(dark)));
                    }
                }
                result.push(make(0.0, 0.0, 0.0, quad.tint));
            }
        }
    }
    SignOutput {
        quads: result,
        missing_resources,
    }
}
