use crate::EntityMeshError;
use crate::block_entity::{BlockDetailOwners, block_detail_owners, dispatch_state, version};
use crate::diagnostics::{EntityMeshDiagnostic, MISSING_TEXT};
#[cfg(test)]
use crate::quad::EntityQuad;
use blockscope_mesh::{Rgba, SignGeometry};
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::{BlockEntity, Region, Scene};
use blockscope_text::{TextComponent, TextOptions, TextRenderer, TextSnapshot, TextStyle};
use std::collections::{BTreeSet, HashMap, HashSet};

mod layout;
pub(crate) use layout::SignText;

const MAX_LINES: usize = 256;
static EMPTY_LINE: NbtValue = NbtValue::String(String::new());

// Raw strings can be JSON; a compound's `text` field is always literal. Rich
// compounds retain the full NBT parsing path rather than lossy string keys.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum LineKey<'a> {
    Raw(&'a str),
    Literal(&'a str),
}

fn line_key(value: &NbtValue) -> Option<LineKey<'_>> {
    match value {
        NbtValue::String(raw) => Some(LineKey::Raw(raw)),
        NbtValue::Compound(fields) if fields.len() == 1 => match fields.get("text") {
            Some(NbtValue::String(text)) => Some(LineKey::Literal(text)),
            _ => None,
        },
        _ => None,
    }
}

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
        let mut visible_lines = HashSet::new();
        let mut hidden_lines = HashSet::new();
        let v = version(scene, r);
        for b in blocks {
            if sign_at(r, b, v).is_none() {
                continue;
            }
            let (fonts, seen) = if owners.owns(index, b.world_pos(r.origin)) {
                (&mut visible, &mut visible_lines)
            } else {
                (&mut hidden, &mut hidden_lines)
            };
            for back in [false, true] {
                let side = components_with_reads(&b.data, back, |_| {});
                for line in side.lines() {
                    // Inherited dye and glow cannot change the requested font IDs.
                    if let Some(key) = line_key(line)
                        && !seen.insert(key)
                    {
                        continue;
                    }
                    collect_component_fonts(&side.component(line), fonts);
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

pub(crate) fn missing_sign_font_diagnostics(
    scene: &Scene,
    text: &TextSnapshot,
) -> Vec<EntityMeshDiagnostic> {
    let mut diagnostics = Vec::new();
    let options = TextOptions::default();
    let mut unavailable = HashMap::new();
    for region in &scene.regions {
        let v = version(scene, region);
        for (index, record) in region.block_entities.iter().enumerate() {
            if !has_text_tags(&record.data) || sign_at(region, record, v).is_none() {
                continue;
            }
            let mut fields = Vec::new();
            for back in [false, true] {
                let side = components_with_reads(&record.data, back, |_| {});
                for (row, line) in side.lines().enumerate() {
                    let key = line_key(line).map(|key| (key, side.color));
                    let missing = key
                        .and_then(|k| unavailable.get(&k).copied())
                        .unwrap_or_else(|| {
                            let missing =
                                text.uses_unavailable_font(&side.component(line), &options);
                            if let Some(key) = key
                                && unavailable.len() < MAX_LINES
                            {
                                unavailable.insert(key, missing);
                            }
                            missing
                        });
                    if missing {
                        with_line_path(side.key, row, |path| fields.push(path.to_string()));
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

pub(crate) struct SignSide<'a> {
    key: Option<&'static str>,
    lines: [Option<&'a NbtValue>; 4],
    len: usize,
    color: u32,
    outline: Option<Rgba>,
}

impl<'a> SignSide<'a> {
    fn lines(&self) -> impl Iterator<Item = &'a NbtValue> + '_ {
        self.lines[..self.len]
            .iter()
            .map(|line| line.unwrap_or(&EMPTY_LINE))
    }

    fn component(&self, value: &NbtValue) -> TextComponent {
        let style = TextStyle {
            color: rgb_color(self.color),
            ..Default::default()
        };
        TextComponent::from_nbt_with_style(value, &style)
    }
}

pub(crate) fn components_with_reads(
    data: &NbtCompound,
    back: bool,
    mut read: impl FnMut(std::fmt::Arguments<'_>),
) -> SignSide<'_> {
    let (key, side) = saved_side(data, back);
    let mut lines = [None; 4];
    let len = if let Some(side) = side {
        if let Some(NbtValue::List(list)) = side.get("messages") {
            for (dst, line) in lines.iter_mut().zip(&list.values) {
                *dst = Some(line);
            }
            list.values.len().min(4)
        } else {
            0
        }
    } else if back {
        0
    } else {
        lines = ["Text1", "Text2", "Text3", "Text4"].map(|k| data.get(k));
        4
    };
    if back && side.is_none() {
        return SignSide {
            key: None,
            lines,
            len,
            color: 0,
            outline: None,
        };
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
    let key = side.map(|_| key);
    for (row, &line) in lines[..len].iter().enumerate() {
        if matches!(line, Some(NbtValue::String(_))) {
            with_line_path(key, row, &mut read);
        }
    }
    SignSide {
        key,
        lines,
        len,
        color: if glowing { rgb } else { dark },
        outline: glowing.then(|| rgb_color(dark)),
    }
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
    let missing_resources = SignText::default()
        .try_sign_quads(geometry, data, text, texture_offset, [0.0; 3], |quad, _| {
            quads.push(quad);
            Ok::<_, std::convert::Infallible>(())
        })
        .unwrap_or_else(|never| match never {});
    SignOutput {
        quads,
        missing_resources,
    }
}
