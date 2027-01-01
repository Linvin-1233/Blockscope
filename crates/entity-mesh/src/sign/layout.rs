use super::{LineKey, MAX_LINES, components_with_reads, line_key};
use crate::{EntityQuad, Transform};
use blockscope_mesh::{NO_TEXTURE, Rgba, SignGeometry};
use blockscope_nbt::NbtCompound;
use blockscope_text::{TextOptions, TextQuad, TextSnapshot};
use std::collections::HashMap;

// One visit has a fixed visible snapshot and at most one hidden audit snapshot.
// Keep only text-local quads: row, outline, yaw and texture offset are applied on replay.
#[derive(Default)]
pub(crate) struct SignText<'a> {
    pub(crate) keep_side: Option<&'a (dyn Fn([f32; 3]) -> bool + Sync)>,
    lines: HashMap<LayoutKey<'a>, Line>,
    quad_bytes: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct LayoutKey<'a> {
    message: LineKey<'a>,
    color: u32,
    hanging: bool,
    visible: bool,
}

#[derive(Default)]
struct Line {
    width: f32,
    quads: Vec<TextQuad>,
    missing: bool,
}

impl<'a> SignText<'a> {
    pub(crate) fn try_sign_quads<E>(
        &mut self,
        geometry: SignGeometry,
        data: &'a NbtCompound,
        text: &TextSnapshot,
        texture_offset: Option<u16>,
        world: [f64; 3],
        mut emit: impl FnMut(EntityQuad) -> Result<(), E>,
    ) -> Result<bool, E> {
        let mut options = None;
        let mut missing = false;
        for back in [false, true] {
            let normal = geometry.model_normal([0.0, 0.0, if back { 1.0 } else { -1.0 }]);
            if self.keep_side.is_some_and(|keep| !keep(normal)) {
                continue;
            }
            let side = components_with_reads(data, back, |_| {});
            if side.len == 0 {
                continue;
            }
            let normal = normal.map(f64::from);
            // Translation still normalizes the f32 model normal in f64. Compute
            // exactly the same inverse transpose once for the entire face.
            let (normal, _) = EntityQuad::transform_normal(normal, Transform::translation(world));
            for (row, value) in side.lines().enumerate() {
                let mut key = line_key(value).map(|message| LayoutKey {
                    message,
                    color: side.color,
                    hanging: geometry.hanging,
                    visible: texture_offset.is_some(),
                });
                let face = Face {
                    geometry,
                    back,
                    world,
                    normal,
                    row: row as f32,
                    outline: side.outline,
                };
                if let Some(line) = key.and_then(|k| self.lines.get(&k)) {
                    missing |= line.missing;
                    if let Some(offset) = texture_offset {
                        for quad in &line.quads {
                            face.emit(quad, line.width, offset, &mut emit)?;
                        }
                    }
                    continue;
                }
                if self.lines.len() >= MAX_LINES {
                    key = None;
                }
                let mut line = Line::default();
                let options = options.get_or_insert_with(|| TextOptions {
                    line_width: if geometry.hanging { 60.0 } else { 90.0 },
                    ..Default::default()
                });
                // Stream even on cache misses. A single glyph can contain many
                // runs; never buffer a whole unbounded line ahead of the quota.
                let diagnostics = text.try_for_each_quad(
                    &side.component(value),
                    options,
                    Some(1),
                    |layout, quad| {
                        if let Some(offset) = texture_offset {
                            let width = layout.lines[0].width;
                            face.emit(&quad, width, offset, &mut emit)?;
                            if key.is_some() {
                                // Share the worker's storage across lines, including long runs.
                                let capacity = (line.quads.len() + 1).next_power_of_two().max(4);
                                if self.quad_bytes + capacity * size_of::<TextQuad>() > 1 << 20 {
                                    key = None;
                                } else {
                                    line.width = width;
                                    line.quads.push(quad);
                                }
                            }
                        }
                        Ok::<_, E>(())
                    },
                )?;
                let resources = text.diagnostics();
                line.missing = diagnostics.missing_glyphs > 0
                    || diagnostics.font_errors > 0
                    || diagnostics.missing_textures > 0
                    || (diagnostics.glyphs_rendered > 0
                        && (resources.font_errors > 0
                            || resources.missing_textures > 0
                            || resources.unsupported_providers > 0));
                missing |= line.missing;
                if let Some(key) = key {
                    self.quad_bytes += line.quads.capacity() * size_of::<TextQuad>();
                    self.lines.insert(key, line);
                }
            }
        }
        Ok(missing)
    }
}

struct Face {
    geometry: SignGeometry,
    back: bool,
    world: [f64; 3],
    normal: [f64; 3],
    row: f32,
    outline: Option<Rgba>,
}

impl Face {
    fn emit<E>(
        &self,
        quad: &TextQuad,
        width: f32,
        offset: u16,
        emit: &mut impl FnMut(EntityQuad) -> Result<(), E>,
    ) -> Result<(), E> {
        let order = [3, 2, 1, 0];
        let uv = order.map(|i| quad.uv[i]);
        let texture = quad.texture.checked_add(offset).unwrap_or(NO_TEXTURE);
        let positions = |dx: f32, dy: f32, depth: f32| {
            order.map(|i| {
                let [x, y] = quad.vertices[i];
                let [x, y, z] = if self.geometry.hanging {
                    [
                        (x - width / 2.0 + dx) * 0.225,
                        -5.12 - (y + self.row * 9.0 - 18.0 + dy) * 0.225,
                        1.168 + depth,
                    ]
                } else {
                    [
                        (x - width / 2.0 + dx) / 6.0,
                        16.0 / 3.0 - (y + self.row * 10.0 - 20.0 + dy) / 6.0,
                        16.0 * 0.046666667 + depth,
                    ]
                };
                self.geometry
                    .transform_point(if self.back { [-x, y, -z] } else { [x, y, z] })
            })
        };
        let mut submit = |points: [[f32; 3]; 4], color| {
            let positions = points.map(|p| {
                let local = p.map(|v| f64::from(v) / 16.0);
                if p.iter().all(|v| v.is_finite()) {
                    std::array::from_fn(|a| local[a] + self.world[a])
                } else {
                    Transform::translation(self.world).apply_point(local)
                }
            });
            emit(EntityQuad::new(
                positions,
                self.normal,
                uv,
                texture,
                color,
                quad.layer,
                false,
            ))
        };
        if let Some(outline) = self.outline {
            // Yaw couples X and Z only. Each outline column shares its X/Z
            // and each row its Y, including the original f32 rounding steps.
            let samples = [-1.0, 0.0, 1.0].map(|d| positions(d, d, -0.002));
            for (x, y) in [
                (0, 0),
                (0, 1),
                (0, 2),
                (1, 0),
                (1, 2),
                (2, 0),
                (2, 1),
                (2, 2),
            ] {
                let points =
                    std::array::from_fn(|i| [samples[x][i][0], samples[y][i][1], samples[x][i][2]]);
                submit(points, outline)?;
            }
        }
        submit(positions(0.0, 0.0, 0.0), quad.tint)
    }
}
