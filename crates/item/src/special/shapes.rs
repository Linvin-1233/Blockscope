//! Numeric cuboids and native renderer placement from the supplied local JARs.
//! No texture payloads, game classes, or visual-review approvals are embedded.
use crate::{ItemStack, SpecialItemModel, Transform};
use blockscope_material::{BlockEntityGeometry, BlockEntityTexture, block_entity_geometry};
use blockscope_mesh::{
    BlockModel, EntityCuboid, FaceDirection, ModelQuad, Rgba, SignGeometry, append_entity_cuboid,
};
use blockscope_scene::BlockStateKey;
use std::collections::BTreeMap;

pub(crate) fn option<'a>(model: &'a SpecialItemModel, name: &str) -> Option<&'a str> {
    model.options.get(name).and_then(serde_json::Value::as_str)
}
pub(crate) fn number(model: &SpecialItemModel, name: &str, default: f32) -> Result<f32, String> {
    match model.options.get(name) {
        None => Ok(default),
        Some(value) => value
            .as_f64()
            .filter(|v| v.is_finite() && v.abs() <= f64::from(f32::MAX))
            .map(|v| v as f32)
            .ok_or_else(|| format!("{name}: expected finite number")),
    }
}
fn state(name: &str, properties: &[(&str, &str)]) -> BlockStateKey {
    BlockStateKey {
        name: format!("minecraft:{name}"),
        properties: properties
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect::<BTreeMap<_, _>>(),
    }
}
fn shared(name: &str, properties: &[(&str, &str)]) -> Result<BlockEntityGeometry, String> {
    block_entity_geometry(&state(name, properties))
        .ok_or_else(|| format!("unavailable vanilla model layer {name}"))
}
fn empty(path: &str) -> BlockEntityGeometry {
    BlockEntityGeometry {
        model: BlockModel {
            quads: Vec::new(),
            is_full_cube: false,
            ambient_occlusion: false,
        },
        textures: vec![BlockEntityTexture {
            path: path.into(),
            tint: Rgba::WHITE,
        }],
        append: false,
    }
}
pub(crate) fn texture_path(value: &str, prefix: &str) -> String {
    let (namespace, path) = value.split_once(':').unwrap_or(("minecraft", value));
    let path = path
        .strip_prefix("textures/")
        .unwrap_or(path)
        .strip_suffix(".png")
        .unwrap_or(path.strip_prefix("textures/").unwrap_or(path));
    if path.starts_with("entity/") || path.starts_with("block/") {
        format!("{namespace}:{path}")
    } else {
        format!("{namespace}:{prefix}{path}")
    }
}
fn cube(
    out: &mut BlockEntityGeometry,
    from: [f32; 3],
    to: [f32; 3],
    uv: [f32; 2],
    atlas: [f32; 2],
    slot: u16,
    matrix: Transform,
) {
    native_cube(out, from, to, uv, atlas, slot, false, matrix);
}
#[allow(clippy::too_many_arguments)]
fn native_cube(
    out: &mut BlockEntityGeometry,
    from: [f32; 3],
    to: [f32; 3],
    uv: [f32; 2],
    atlas: [f32; 2],
    slot: u16,
    mirror: bool,
    matrix: Transform,
) {
    // The shared primitive consumes extracted Y-up cube bounds. Convert native
    // vanilla Y-down cuboids before emission, preserving their atlas orientation.
    let native = Transform::scale([1.0, -1.0, 1.0])
        .then(Transform::translate([0.0, 24.0, 0.0]))
        .then(matrix);
    append_entity_cuboid(
        &mut out.model.quads,
        EntityCuboid {
            from: [from[0], 24.0 - to[1], from[2]],
            to: [to[0], 24.0 - from[1], to[2]],
            uv,
            inflate: 0.0,
            mirror,
        },
        atlas,
        slot,
        native.matrix,
    );
}
fn pivot_rotation(pivot: [f32; 3], degrees: [f32; 3]) -> Transform {
    Transform::translate(pivot.map(|v| -v))
        .then(Transform::rotate_xyz(degrees))
        .then(Transform::translate(pivot))
}

/// Geometry is in the renderer's native pixel frame. Placement is applied only
/// for pre-26.1 renderers; 26.1+ item JSON supplies those matrices explicitly.
pub(crate) fn build(
    special: &SpecialItemModel,
    stack: &ItemStack,
    version: i32,
) -> Result<(BlockEntityGeometry, Transform), String> {
    for name in [
        "texture",
        "kind",
        "color",
        "wood_type",
        "pose",
        "orientation",
        "chest_type",
        "attachment",
    ] {
        if special
            .options
            .get(name)
            .is_some_and(|value| !value.is_string())
        {
            return Err(format!("{name}: expected string"));
        }
    }
    let id = stack.id.strip_prefix("minecraft:").unwrap_or(&stack.id);
    let modern = version >= 4786;
    let mut placement = Transform::IDENTITY;
    let geometry = match special.kind.as_str() {
        "chest" => {
            let chest_type = option(special, "chest_type").unwrap_or("single");
            if !matches!(chest_type, "single" | "left" | "right") {
                return Err(format!("chest_type: invalid chest half {chest_type}"));
            }
            let mut geometry = shared(
                if id.ends_with("chest") { id } else { "chest" },
                &[("facing", "south"), ("type", chest_type)],
            )?;
            if let Some(texture) = option(special, "texture") {
                geometry.textures[0].path = texture_path(texture, "entity/chest/");
            }
            let openness = number(special, "openness", 0.0)?;
            // ChestModel.setupAnim receives the exact codec value, not saved inventories.
            let angle = -openness * 90.0;
            let rotation = pivot_rotation([0.0, 9.0, 1.0], [angle, 0.0, 0.0]);
            for q in &mut geometry.model.quads[6..] {
                map_quad(q, rotation);
            }
            geometry
        }
        "conduit" => {
            let mut geometry = shared("conduit", &[])?;
            // Undo C's block origin: the shell's native center is (0,0,0).
            map(&mut geometry, Transform::translate([-8.0, -8.0, -8.0]));
            if !modern {
                placement = Transform::translate([8.0; 3]);
            }
            geometry
        }
        "bell" => shared("bell", &[])?,
        "decorated_pot" => shared("decorated_pot", &[("facing", "north")])?,
        "bed" => bed(special, id)?,
        "head" | "player_head" => {
            let kind = if special.kind == "player_head" {
                "player"
            } else {
                option(special, "kind").unwrap_or_else(|| {
                    id.strip_suffix("_head")
                        .or_else(|| id.strip_suffix("_skull"))
                        .unwrap_or("skeleton")
                })
            };
            let name = match kind {
                "player" => "player_head",
                "skeleton" => "skeleton_skull",
                "wither_skeleton" => "wither_skeleton_skull",
                "zombie" => "zombie_head",
                "creeper" => "creeper_head",
                "dragon" => "dragon_head",
                "piglin" => "piglin_head",
                _ => return Err(format!("kind: unknown vanilla skull {kind}")),
            };
            if number(special, "animation", 0.0)? != 0.0 {
                return Err("nonzero skull animation requires a named-part pose API; C currently exports flattened initial-phase geometry only".into());
            }
            let mut geometry = shared(name, &[("rotation", "0")])?;
            // Invert the shared standing-skull root, retaining exact hat/ear/jaw poses.
            map(
                &mut geometry,
                Transform::translate([-8.0, 0.0, -8.0]).then(Transform::scale([-1.0, -1.0, 1.0])),
            );
            if let Some(texture) = option(special, "texture") {
                geometry.textures[0].path = texture_path(texture, "entity/");
            }
            if !modern {
                placement =
                    Transform::scale([1.0, -1.0, -1.0]).then(Transform::translate([8.0, 0.0, 8.0]));
            }
            geometry
        }
        "shulker_box" => {
            let mut geometry = shared(
                if id.ends_with("shulker_box") {
                    id
                } else {
                    "shulker_box"
                },
                &[("facing", "up")],
            )?;
            // C uses the block renderer's shrink and origin; special JSON moved
            // both into its node transformation in 26.1.
            // Native ShulkerModel vertices: x/z=-8..8, y=8..24.
            map(
                &mut geometry,
                Transform::translate([-8.0; 3])
                    .then(Transform::scale([1.0 / 0.9995; 3]))
                    .then(Transform::scale([1.0, -1.0, -1.0]))
                    .then(Transform::translate([0.0, 16.0, 0.0])),
            );
            let open = number(special, "openness", 0.0)?;
            let lid = pivot_rotation([0.0, 24.0, 0.0], [0.0, 270.0 * open, 0.0])
                .then(Transform::translate([0.0, -8.0 * open, 0.0]));
            // C emits base then lid; both contain exactly six atlas faces.
            for quad in &mut geometry.model.quads[6..] {
                map_quad(quad, lid);
            }
            if let Some(texture) = option(special, "texture") {
                geometry.textures[0].path = texture_path(texture, "entity/shulker/");
            }
            if !modern {
                let orientation = match option(special, "orientation").unwrap_or("up") {
                    "up" => Transform::IDENTITY,
                    "down" => Transform::rotate_x(180.0),
                    "north" => Transform::rotate_z(180.0).then(Transform::rotate_x(90.0)),
                    "south" => Transform::rotate_x(90.0),
                    "west" => Transform::rotate_z(90.0).then(Transform::rotate_x(90.0)),
                    "east" => Transform::rotate_z(-90.0).then(Transform::rotate_x(90.0)),
                    value => return Err(format!("orientation: unknown direction {value}")),
                };
                placement = Transform::translate([0.0, -16.0, 0.0])
                    .then(Transform::scale([1.0, -1.0, -1.0]))
                    .then(orientation)
                    .then(Transform::scale([0.9995; 3]))
                    .then(Transform::translate([8.0; 3]));
            }
            geometry
        }
        "copper_golem_statue" => {
            let pose = option(special, "pose").unwrap_or("standing");
            if !matches!(pose, "standing" | "sitting" | "running" | "star") {
                return Err(format!("pose: unknown statue pose {pose}"));
            }
            let mut geometry = shared(
                if id.ends_with("copper_golem_statue") {
                    id
                } else {
                    "copper_golem_statue"
                },
                &[("facing", "north"), ("copper_golem_pose", pose)],
            )?;
            // Undo the world render root; the special renderer has the same
            // baked/model pose but receives its origin from item JSON.
            map(
                &mut geometry,
                Transform::translate([-8.0, 0.0, -8.0]).then(Transform::scale([-1.0, 1.0, 1.0])),
            );
            if let Some(texture) = option(special, "texture") {
                geometry.textures[0].path = texture_path(texture, "");
            }
            if modern {
                map(
                    &mut geometry,
                    Transform::scale([1.0, -1.0, -1.0])
                        .then(Transform::translate([0.0, 24.0, 0.0])),
                );
            } else {
                placement =
                    Transform::scale([-1.0, 1.0, 1.0]).then(Transform::translate([8.0, 0.0, 8.0]));
            }
            geometry
        }
        "banner" => {
            let (geometry, root) = banner(special, id)?;
            if !modern {
                placement = root;
            }
            geometry
        }
        "shield" => {
            let mut geometry = empty(if modern {
                "entity/shield/shield_base_nopattern"
            } else {
                "entity/shield_base_nopattern"
            });
            // ShieldModel.createLayer: handle and plate, 64x64 atlas.
            cube(
                &mut geometry,
                [-1.0, -3.0, -1.0],
                [1.0, 3.0, 5.0],
                [26.0, 0.0],
                [64.0; 2],
                0,
                Transform::IDENTITY,
            );
            cube(
                &mut geometry,
                [-6.0, -11.0, -2.0],
                [6.0, 11.0, -1.0],
                [0.0, 0.0],
                [64.0; 2],
                0,
                Transform::IDENTITY,
            );
            if !modern {
                placement = Transform::scale([1.0, -1.0, -1.0]);
            }
            geometry
        }
        "trident" => {
            let mut geometry = empty(if modern {
                "entity/trident/trident"
            } else {
                "entity/trident"
            });
            for (from, to, uv, mirror) in [
                ([-0.5, 2.0, -0.5], [0.5, 27.0, 0.5], [0.0, 6.0], false),
                ([-1.5, 0.0, -0.5], [1.5, 2.0, 0.5], [4.0, 0.0], false),
                ([-2.5, -3.0, -0.5], [-1.5, 1.0, 0.5], [4.0, 3.0], false),
                ([-0.5, -4.0, -0.5], [0.5, 0.0, 0.5], [0.0, 0.0], false),
                ([1.5, -3.0, -0.5], [2.5, 1.0, 0.5], [4.0, 3.0], true),
            ] {
                native_cube(
                    &mut geometry,
                    from,
                    to,
                    uv,
                    [32.0; 2],
                    0,
                    mirror,
                    Transform::IDENTITY,
                );
            }
            if !modern {
                placement = Transform::scale([1.0, -1.0, -1.0]);
            }
            geometry
        }
        "book" => book(special)?,
        "standing_sign" | "hanging_sign" => sign(special, id)?,
        kind => return Err(format!("no native geometry renderer for {kind}")),
    };
    Ok((geometry, placement))
}

fn bed(special: &SpecialItemModel, id: &str) -> Result<BlockEntityGeometry, String> {
    let color = id.strip_suffix("_bed").unwrap_or("red");
    let name = format!("{color}_bed");
    let mut head = shared(&name, &[("facing", "south"), ("part", "head")])?;
    let mut foot = shared(&name, &[("facing", "south"), ("part", "foot")])?;
    map(&mut foot, Transform::translate([0.0, 0.0, -16.0]));
    head.model.quads.extend(foot.model.quads);
    if let Some(texture) = option(special, "texture") {
        head.textures[0].path = texture_path(texture, "entity/bed/");
    }
    Ok(head)
}
fn banner(
    special: &SpecialItemModel,
    id: &str,
) -> Result<(BlockEntityGeometry, Transform), String> {
    let mut geometry = empty("entity/banner_base");
    let color =
        option(special, "color").unwrap_or_else(|| id.strip_suffix("_banner").unwrap_or("white"));
    let tint = crate::special_components::dye(color)
        .ok_or_else(|| format!("color: unknown dye {color}"))?;
    geometry.textures.push(BlockEntityTexture {
        path: "entity/banner/base".into(),
        tint,
    });
    let attachment = option(special, "attachment").unwrap_or("ground");
    let (from, to, pivot) = match attachment {
        "ground" => {
            cube(
                &mut geometry,
                [-10.0, -44.0, -1.0],
                [10.0, -42.0, 1.0],
                [0.0, 42.0],
                [64.0; 2],
                0,
                Transform::IDENTITY,
            );
            cube(
                &mut geometry,
                [-1.0, -42.0, -1.0],
                [1.0, 0.0, 1.0],
                [44.0, 0.0],
                [64.0; 2],
                0,
                Transform::IDENTITY,
            );
            ([-10.0, -44.0, -2.0], [10.0, -4.0, -1.0], [0.0, -44.0, 0.0])
        }
        "wall" => {
            cube(
                &mut geometry,
                [-10.0, -20.5, 9.5],
                [10.0, -18.5, 11.5],
                [0.0, 42.0],
                [64.0; 2],
                0,
                Transform::IDENTITY,
            );
            ([-10.0, -20.5, 8.5], [10.0, 19.5, 9.5], [0.0, -20.5, 10.5])
        }
        _ => {
            return Err(format!(
                "attachment: unknown banner attachment {attachment}"
            ));
        }
    };
    let cloth = pivot_rotation(pivot, [-0.45, 0.0, 0.0]);
    cube(&mut geometry, from, to, [0.0, 0.0], [64.0; 2], 0, cloth);
    cube(&mut geometry, from, to, [0.0, 0.0], [64.0; 2], 1, cloth);
    let root = Transform::scale([2.0 / 3.0, -2.0 / 3.0, -2.0 / 3.0])
        .then(Transform::translate([8.0, 0.0, 8.0]));
    Ok((geometry, root))
}
fn book(special: &SpecialItemModel) -> Result<BlockEntityGeometry, String> {
    let open = number(special, "open_angle", 0.0)?;
    let p1 = number(special, "page1", 0.0)?;
    let p2 = number(special, "page2", 0.0)?;
    let mut geometry = empty("entity/enchanting_table_book");
    let offset = open.to_radians().sin();
    // Native BookModel cubes are true planes, not thin cuboid approximations.
    for (from, to, uv, pivot, angle, x) in [
        (
            [-6.0, -5.0, -1.0],
            [0.0, 5.0, -1.0],
            [0.0, 0.0],
            [0.0, 0.0, -1.0],
            180.0 + open,
            0.0,
        ),
        (
            [0.0, -5.0, 1.0],
            [6.0, 5.0, 1.0],
            [16.0, 0.0],
            [0.0, 0.0, 1.0],
            -open,
            0.0,
        ),
        (
            [-1.0, -5.0, 0.0],
            [1.0, 5.0, 0.0],
            [12.0, 0.0],
            [0.0; 3],
            90.0,
            0.0,
        ),
        (
            [0.0, -4.0, -0.99],
            [5.0, 4.0, 0.01],
            [0.0, 10.0],
            [0.0; 3],
            open,
            offset,
        ),
        (
            [0.0, -4.0, -0.01],
            [5.0, 4.0, 0.99],
            [12.0, 10.0],
            [0.0; 3],
            -open,
            offset,
        ),
        (
            [0.0, -4.0, 0.0],
            [5.0, 4.0, 0.0],
            [24.0, 10.0],
            [0.0; 3],
            open * (1.0 - 2.0 * p1),
            offset,
        ),
        (
            [0.0, -4.0, 0.0],
            [5.0, 4.0, 0.0],
            [24.0, 10.0],
            [0.0; 3],
            open * (1.0 - 2.0 * p2),
            offset,
        ),
    ] {
        cube(
            &mut geometry,
            from,
            to,
            uv,
            [64.0, 32.0],
            0,
            pivot_rotation(pivot, [0.0, angle, 0.0]).then(Transform::translate([x, 0.0, 0.0])),
        );
    }
    Ok(geometry)
}
fn sign(special: &SpecialItemModel, id: &str) -> Result<BlockEntityGeometry, String> {
    let hanging = special.kind == "hanging_sign";
    let wood = option(special, "wood_type").unwrap_or_else(|| {
        id.strip_suffix(if hanging { "_hanging_sign" } else { "_sign" })
            .unwrap_or("oak")
    });
    let name = format!("{wood}{}", if hanging { "_hanging_sign" } else { "_sign" });
    let sign = SignGeometry::from_state(&state(&name, &[("rotation", "0"), ("attached", "true")]))
        .ok_or_else(|| format!("wood_type: unknown vanilla wood {wood}"))?;
    let mut geometry = empty(&format!(
        "entity/signs/{}{wood}",
        if hanging { "hanging/" } else { "" }
    ));
    if hanging {
        geometry.model = sign.hanging_model(0);
        // hru's item root is T(.5,.9375,.5)*T(0,-.3125,0)*S(1,-1,-1).
        // SignGeometry uses that same net Y=10-pixel origin and ceiling-middle chains.
    } else {
        let root = Transform::scale([2.0 / 3.0, -2.0 / 3.0, -2.0 / 3.0])
            .then(Transform::translate([8.0, 8.0, 8.0]));
        for part in sign.parts() {
            cube(
                &mut geometry,
                part.from,
                part.to,
                part.uv,
                [64.0, 32.0],
                0,
                root,
            );
        }
    }
    if let Some(texture) = option(special, "texture") {
        geometry.textures[0].path = texture_path(
            texture,
            if hanging {
                "entity/signs/hanging/"
            } else {
                "entity/signs/"
            },
        );
    }
    Ok(geometry)
}

pub(crate) fn map(geometry: &mut BlockEntityGeometry, transform: Transform) {
    for quad in &mut geometry.model.quads {
        map_quad(quad, transform);
    }
}
pub(crate) fn map_quad(quad: &mut ModelQuad, transform: Transform) {
    let m = transform.matrix;
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    quad.vertices = quad.vertices.map(|p| transform.apply_point(p));
    if det < 0.0 {
        quad.vertices.reverse();
        quad.uv.reverse();
    }
    let a: [f32; 3] = std::array::from_fn(|i| quad.vertices[1][i] - quad.vertices[0][i]);
    let b: [f32; 3] = std::array::from_fn(|i| quad.vertices[2][i] - quad.vertices[0][i]);
    let normal = [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ];
    let length = normal.iter().map(|v| v * v).sum::<f32>().sqrt();
    if length > f32::EPSILON {
        quad.normal = normal.map(|v| v / length);
    }
    quad.face = FaceDirection::ALL
        .into_iter()
        .max_by(|a, b| {
            let dot =
                |f: FaceDirection| (0..3).map(|i| f.normal()[i] * quad.normal[i]).sum::<f32>();
            dot(*a).total_cmp(&dot(*b))
        })
        .unwrap();
    quad.cullface = None;
}
