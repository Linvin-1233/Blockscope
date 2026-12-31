use crate::EntityMeshError;
use crate::block_entity::{BlockDetailOwners, block_detail_owners, dispatch_state, version};
use crate::diagnostics::{EntityMeshDiagnostic, MISSING_TEXT};
use crate::quad::EntityQuad;
use blockscope_mesh::{NO_TEXTURE, Rgba, SignGeometry};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::{BlockEntity, Region, Scene};
use blockscope_text::{TextComponent, TextOptions, TextRenderer, TextSnapshot, TextStyle};
use std::collections::BTreeSet;

pub(crate) fn has_text_tags(data: &NbtCompound) -> bool {
    [
        "front_text",
        "back_text",
        "Text1",
        "Text2",
        "Text3",
        "Text4",
    ]
    .iter()
    .any(|key| data.get(key).is_some())
}

pub(crate) fn sign_at(region: &Region, record: &BlockEntity, version: i32) -> Option<SignGeometry> {
    SignGeometry::from_state(dispatch_state(region, record, version).ok()??)
}

// Only preparation visits overwritten records. Replay indexes visible geometry only.
#[derive(Default)]
pub(crate) struct SignAudit<'a> {
    pub owners: BlockDetailOwners,
    pub text: Option<TextSnapshot>,
    pub keep_side: Option<&'a (dyn Fn([f32; 3]) -> bool + Sync)>,
}

// A translation preserves the extrema. Keep only the last board in this
// record run, independently of the text saved on either side.
#[derive(Default)]
pub(crate) struct BoardBounds {
    geometry: Option<SignGeometry>,
    extrema: [[f64; 3]; 2],
}

impl BoardBounds {
    pub fn at(&mut self, geometry: SignGeometry, world: [f64; 3]) -> [[f64; 3]; 2] {
        if self.geometry != Some(geometry) {
            self.geometry = Some(geometry);
            self.extrema = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
            for point in geometry.model().quads.iter().flat_map(|q| q.vertices) {
                for (axis, v) in point.into_iter().enumerate() {
                    let value = f64::from(v) / 16.;
                    self.extrema[0][axis] = self.extrema[0][axis].min(value);
                    self.extrema[1][axis] = self.extrema[1][axis].max(value);
                }
            }
        }
        self.extrema
            .map(|p| std::array::from_fn(|a| world[a] + p[a]))
    }
}

pub(crate) fn sign_owners(
    scene: &Scene,
    max_records: usize,
) -> Result<BlockDetailOwners, EntityMeshError> {
    let positions = scene.regions.iter().flat_map(|region| {
        let v = version(scene, region);
        region.block_entities.iter().filter_map(move |record| {
            sign_at(region, record, v).map(|_| Some(record.world_pos(region.origin)))
        })
    });
    block_detail_owners(scene, max_records, positions)
}

/// A legacy sign can omit Text1 while retaining a later line.
pub fn has_sign_text(scene: &Scene) -> bool {
    scene.regions.iter().any(|region| {
        let v = version(scene, region);
        region
            .block_entities
            .iter()
            .any(|b| has_text_tags(&b.data) && sign_at(region, b, v).is_some())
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
    let (fonts, _) = sign_fonts(scene, &BlockDetailOwners::default(), 1);
    for id in fonts {
        let _ = renderer.load_font(&id);
    }
}

pub(crate) fn sign_fonts(
    scene: &Scene,
    owners: &BlockDetailOwners,
    threads: u32,
) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut visible = BTreeSet::new();
    let mut hidden = BTreeSet::new();
    let jobs = scene
        .regions
        .iter()
        .enumerate()
        .flat_map(|(index, r)| {
            r.block_entities
                .chunks(256)
                .map(move |blocks| (index, r, blocks))
        })
        .collect::<Vec<_>>();
    let workers = blockscope_parallel::Workers::new(if cfg!(target_arch = "wasm32") {
        1
    } else {
        blockscope_scene::worker_count(threads, jobs.len())
    });
    for (v, h) in workers.map(jobs, |_, (index, r, blocks)| {
        let mut visible = BTreeSet::new();
        let mut hidden = BTreeSet::new();
        let v = version(scene, r);
        for b in blocks {
            if sign_at(r, b, v).is_none() {
                continue;
            }
            let fonts = if owners.owns(index, b.world_pos(r.origin)) {
                &mut visible
            } else {
                &mut hidden
            };
            for back in [false, true] {
                for component in components(&b.data, back).0 {
                    collect_component_fonts(&component, fonts);
                }
            }
        }
        (visible, hidden)
    }) {
        visible.extend(v);
        hidden.extend(h);
    }
    for component in crate::block_entity::collect_block_entity_text_components(scene) {
        collect_component_fonts(&component, &mut visible);
    }
    (visible, hidden)
}

fn components(data: &NbtCompound, back: bool) -> (Vec<TextComponent>, bool, u32) {
    components_with_reads(data, back, |_| {})
}

pub(crate) fn missing_sign_font_diagnostics(
    scene: &Scene,
    text: &TextSnapshot,
) -> Vec<EntityMeshDiagnostic> {
    let mut diagnostics = Vec::new();
    let options = TextOptions::default();
    for region in &scene.regions {
        let v = version(scene, region);
        for (index, record) in region.block_entities.iter().enumerate() {
            if !has_text_tags(&record.data) || sign_at(region, record, v).is_none() {
                continue;
            }
            let mut fields = Vec::new();
            for back in [false, true] {
                let (key, side) = saved_side(&record.data, back);
                for (row, line) in components(&record.data, back).0.iter().enumerate() {
                    if text.uses_unavailable_font(line, &options) {
                        with_line_path(side.map(|_| key), row, |path| {
                            fields.push(path.to_string())
                        });
                    }
                }
            }
            if !fields.is_empty() {
                let id = if record.id.len() <= 128
                    && record
                        .id
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"_:-./".contains(&c))
                {
                    &record.id
                } else {
                    "<invalid>"
                };
                diagnostics.push(EntityMeshDiagnostic::new(
                    &region.name,
                    id,
                    None,
                    index,
                    MISSING_TEXT,
                    format!(
                        "block {:?}: sign font unavailable at {}",
                        record.local_pos,
                        fields.join(", ")
                    ),
                ));
            }
        }
    }
    diagnostics.sort_by(|a, b| (&a.region, a.entity_index).cmp(&(&b.region, b.entity_index)));
    diagnostics
}

fn saved_side(data: &NbtCompound, back: bool) -> (&'static str, Option<&NbtCompound>) {
    let key = if back { "back_text" } else { "front_text" };
    let side = match data.get(key) {
        Some(NbtValue::Compound(side)) => Some(side),
        _ => None,
    };
    (key, side)
}

fn with_line_path(side: Option<&str>, row: usize, read: impl FnOnce(std::fmt::Arguments<'_>)) {
    if let Some(side) = side {
        read(format_args!("{side}.messages[{row}]"));
    } else {
        read(format_args!("Text{}", row + 1));
    }
}

pub(crate) fn components_with_reads(
    data: &NbtCompound,
    back: bool,
    mut read: impl FnMut(std::fmt::Arguments<'_>),
) -> (Vec<TextComponent>, bool, u32) {
    let (key, side) = saved_side(data, back);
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
                    with_line_path(side.map(|_| key), i, &mut read);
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

#[cfg(test)]
struct SignOutput {
    quads: Vec<EntityQuad>,
    missing_resources: bool,
}

#[cfg(test)]
fn sign_quads(
    geometry: SignGeometry,
    data: &NbtCompound,
    text: &TextSnapshot,
    texture_offset: Option<u16>,
) -> SignOutput {
    let mut quads = Vec::new();
    let missing_resources = try_sign_quads(
        geometry,
        data,
        text,
        texture_offset,
        [0.; 3],
        None,
        |quad| {
            quads.push(quad);
            Ok::<_, std::convert::Infallible>(())
        },
    )
    .unwrap_or_else(|never| match never {});
    SignOutput {
        quads,
        missing_resources,
    }
}

pub(crate) fn try_sign_quads<E>(
    geometry: SignGeometry,
    data: &NbtCompound,
    text: &TextSnapshot,
    texture_offset: Option<u16>,
    world: [f64; 3],
    keep_side: Option<&(dyn Fn([f32; 3]) -> bool + Sync)>,
    mut emit: impl FnMut(EntityQuad) -> Result<(), E>,
) -> Result<bool, E> {
    let options = TextOptions {
        line_width: if geometry.hanging { 60.0 } else { 90.0 },
        ..Default::default()
    };
    let resources = text.diagnostics();
    let mut missing_resources = false;
    for back in [false, true] {
        // All glyphs and outline copies on this side have the same normal.
        // A world translation leaves only the normalization step.
        let normal = geometry
            .model_normal([0., 0., if back { 1. } else { -1. }])
            .map(f64::from);
        let [x, y, z] = normal;
        let length = (x * x + y * y + z * z).sqrt();
        let normal = normal.map(|v| v / length);
        if keep_side.is_some_and(|keep| !keep(normal.map(|v| v as f32))) {
            continue;
        }
        let (lines, glowing, dark) = components(data, back);
        for (row, line) in lines.iter().enumerate() {
            // A sign displays only the first wrapped fragment of each saved line.
            let diagnostics = text.try_for_each_quad(line, &options, Some(1), |layout, quad| {
                let Some(offset) = texture_offset else {
                    return Ok(());
                };
                let width = layout.lines[0].width;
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
                        let local = geometry.transform_point([
                            if back { -x } else { x },
                            y,
                            if back { -z } else { z },
                        ]);
                        std::array::from_fn(|a| f64::from(local[a]) / 16.0 + world[a])
                    });
                    EntityQuad::new(
                        positions,
                        normal,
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
                        emit(make(x, y, -0.002, rgb_color(dark)))?;
                    }
                }
                emit(make(0.0, 0.0, 0.0, quad.tint))
            })?;
            missing_resources |= diagnostics.missing_glyphs > 0
                || diagnostics.font_errors > 0
                || diagnostics.missing_textures > 0
                || (diagnostics.glyphs_rendered > 0
                    && (resources.font_errors > 0
                        || resources.missing_textures > 0
                        || resources.unsupported_providers > 0));
        }
    }
    Ok(missing_resources)
}
