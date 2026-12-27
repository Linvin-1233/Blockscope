//! Static block-entity layers. Geometry uses model pixels and texture-slot IDs;
//! resource preparation maps slots to the final immutable texture table.
mod chest;
mod data;
mod fixtures;
pub(crate) mod primitive;

use crate::{BlockModel, NO_TEXTURE, Rgba};
use blockscope_scene::BlockStateKey;
use fixtures::{banner, beacon, book, pot, statue};
use primitive::{Matrix, add_cube, cube, model, parts, resting, transform};

pub use primitive::{Cube as EntityCuboid, append_entity_cuboid};

#[derive(Debug, Clone)]
pub struct BlockEntityTexture {
    pub path: String,
    pub tint: Rgba,
}

#[derive(Debug, Clone)]
pub struct BlockEntityGeometry {
    pub model: BlockModel,
    pub textures: Vec<BlockEntityTexture>,
    /// Append to the ordinary block model, rather than replacing it.
    pub append: bool,
}

/// Resolve only registered vanilla static renderer layers, without IO or NBT.
/// Animation inputs which are not saved use the renderer's initial phase.
/// Baked-layer dimensions and poses are from the supplied 26.2 client. Beds
/// retain the legacy 64x64 atlas for older packs; modern bed pack models win.
pub fn block_entity_geometry(state: &BlockStateKey) -> Option<BlockEntityGeometry> {
    let name = minecraft_path(&state.name)?;
    if let Some(geometry) = chest::chest(state, name) {
        return Some(geometry);
    }
    if let Some(color) = name.strip_suffix("_bed").filter(|c| dye(c).is_some()) {
        return Some(bed(state, color));
    }
    if name == "shulker_box"
        || name
            .strip_suffix("_shulker_box")
            .is_some_and(|c| dye(c).is_some())
    {
        return Some(shulker(state, name));
    }
    if let Some(head) = skull_kind(name) {
        return Some(skull(state, name, head));
    }
    if let Some(color) = name
        .strip_suffix("_wall_banner")
        .or_else(|| name.strip_suffix("_banner"))
        .and_then(dye)
    {
        return Some(banner(state, name.contains("_wall_banner"), color));
    }
    match name {
        "decorated_pot" => Some(pot(state)),
        "beacon" => Some(beacon()),
        "conduit" => {
            let mut geometry = single("entity/conduit/base", false);
            add_cube(
                &mut geometry.model,
                cube([-3.0, 21.0, -3.0], [3.0, 27.0, 3.0], [0.0, 0.0]),
                [32.0, 16.0],
                0,
                Matrix::scale([1.0, -1.0, 1.0]).then(Matrix::translate([8.0, 32.0, 8.0])),
            );
            Some(geometry)
        }
        "bell" => {
            let mut geometry = single("entity/bell/bell_body", true);
            parts(
                &mut geometry.model,
                data::BELL,
                [32.0, 32.0],
                0,
                Matrix::scale([1.0, -1.0, 1.0]).then(Matrix::translate([0.0, 24.0, 0.0])),
                &resting,
            );
            Some(geometry)
        }
        "lectern" if prop(state, "has_book") == Some("true") => Some(book(state, true)),
        "enchanting_table" => Some(book(state, false)),
        _ if statue_name(name) => Some(statue(state, name)),
        _ => None,
    }
}

/// Color-only fallback of exactly the same static geometry used by materials.
/// Append-only layers are combined with the normal fallback body by the caller.
pub(crate) fn fallback_geometry(state: &BlockStateKey) -> Option<(BlockModel, bool)> {
    let mut geometry = block_entity_geometry(state)?;
    for quad in &mut geometry.model.quads {
        quad.tint = geometry.textures[quad.texture as usize].tint;
        quad.texture = NO_TEXTURE;
    }
    Some((geometry.model, geometry.append))
}

fn single(path: &str, append: bool) -> BlockEntityGeometry {
    BlockEntityGeometry {
        model: model(),
        textures: vec![texture(path, Rgba::WHITE)],
        append,
    }
}

fn texture(path: &str, tint: Rgba) -> BlockEntityTexture {
    BlockEntityTexture {
        path: path.into(),
        tint,
    }
}

pub(super) fn minecraft_path(name: &str) -> Option<&str> {
    match name.split_once(':') {
        Some(("minecraft", path)) => Some(path),
        Some(_) => None,
        None => Some(name),
    }
}

fn prop<'a>(state: &'a BlockStateKey, key: &str) -> Option<&'a str> {
    state.properties.get(key).map(String::as_str)
}

fn yaw(state: &BlockStateKey) -> f32 {
    match prop(state, "facing").unwrap_or("north") {
        "south" => 0.0,
        "west" => 90.0,
        "north" => 180.0,
        "east" => 270.0,
        _ => 180.0,
    }
}

fn rotation(state: &BlockStateKey) -> f32 {
    prop(state, "rotation")
        .and_then(|v| v.parse::<u8>().ok())
        .filter(|v| *v < 16)
        .unwrap_or(0) as f32
        * 22.5
}

fn around_center(degrees: f32) -> Matrix {
    Matrix::translate([-8.0, -8.0, -8.0])
        .then(Matrix::rotate([0.0, degrees, 0.0]))
        .then(Matrix::translate([8.0, 8.0, 8.0]))
}

fn bed(state: &BlockStateKey, color: &str) -> BlockEntityGeometry {
    let head = prop(state, "part").unwrap_or("foot") == "head";
    let mut geometry = single(&format!("entity/bed/{color}"), false);
    // BedRenderer rotates the 16x16x6 mattress into the horizontal plane.
    let root = Matrix::scale([1.0, -1.0, 1.0])
        .then(Matrix::rotate([90.0, 0.0, 0.0]))
        .then(Matrix::translate([0.0, 9.0, 0.0]));
    add_cube(
        &mut geometry.model,
        cube(
            [0.0, -16.0, 0.0],
            [16.0, 0.0, 6.0],
            [0.0, if head { 0.0 } else { 22.0 }],
        ),
        [64.0, 64.0],
        0,
        root,
    );
    // Original 1.20.1 BedRenderer layer: the legs have independent X/Z
    // rotations. Keeping those rotations also keeps each leg's atlas upright.
    let z = if head { 0.0 } else { -16.0 };
    for (x, v, angle) in [
        (
            0.0,
            if head { 6.0 } else { 0.0 },
            if head { 90.0 } else { 0.0 },
        ),
        (
            -16.0,
            if head { 18.0 } else { 12.0 },
            if head { 180.0 } else { 270.0 },
        ),
    ] {
        let leg = Matrix::scale([1.0, -1.0, 1.0])
            .then(Matrix::rotate([90.0, 0.0, angle]))
            .then(Matrix::rotate([90.0, 0.0, 0.0]))
            .then(Matrix::translate([0.0, 9.0, 0.0]));
        add_cube(
            &mut geometry.model,
            cube([x, -9.0, z], [x + 3.0, -6.0, z + 3.0], [50.0, v]),
            [64.0, 64.0],
            0,
            leg,
        );
    }
    // The north-facing model has the head's legs at the north edge.
    transform(&mut geometry.model, around_center(180.0 - yaw(state)));
    geometry
}

fn shulker(state: &BlockStateKey, name: &str) -> BlockEntityGeometry {
    let color = name.strip_suffix("_shulker_box");
    let path = color.map_or_else(
        || "entity/shulker/shulker".into(),
        |c| format!("entity/shulker/shulker_{c}"),
    );
    let mut geometry = single(&path, false);
    let facing = match prop(state, "facing").unwrap_or("up") {
        "down" => Matrix::rotate([180.0, 0.0, 0.0]),
        // Direction.getRotation uses JOML rotationXYZ, so Z is applied
        // before X here. A shortest-arc up-to-facing rotation loses UV roll.
        "north" => Matrix::rotate([0.0, 0.0, 180.0]).then(Matrix::rotate([90.0, 0.0, 0.0])),
        "south" => Matrix::rotate([90.0, 0.0, 0.0]),
        "west" => Matrix::rotate([0.0, 0.0, 90.0]).then(Matrix::rotate([90.0, 0.0, 0.0])),
        "east" => Matrix::rotate([0.0, 0.0, -90.0]).then(Matrix::rotate([90.0, 0.0, 0.0])),
        _ => Matrix::IDENTITY,
    };
    let root = Matrix::translate([0.0, -8.0, 0.0])
        .then(Matrix::scale([1.0, 1.0, -1.0]))
        .then(facing)
        .then(Matrix::scale([0.9995; 3]))
        .then(Matrix::translate([8.0; 3]));
    parts(
        &mut geometry.model,
        data::SHULKER,
        [64.0, 64.0],
        0,
        root,
        &resting,
    );
    geometry
}

fn skull_kind(name: &str) -> Option<&'static str> {
    match name {
        "skeleton_skull" | "skeleton_wall_skull" => Some("skeleton"),
        "wither_skeleton_skull" | "wither_skeleton_wall_skull" => Some("wither_skeleton"),
        "zombie_head" | "zombie_wall_head" => Some("zombie"),
        "creeper_head" | "creeper_wall_head" => Some("creeper"),
        "dragon_head" | "dragon_wall_head" => Some("dragon"),
        "piglin_head" | "piglin_wall_head" => Some("piglin"),
        "player_head" | "player_wall_head" => Some("player"),
        _ => None,
    }
}

fn skull(state: &BlockStateKey, name: &str, kind: &str) -> BlockEntityGeometry {
    let (layer, path, atlas) = match kind {
        "wither_skeleton" => (
            data::SKELETON,
            "entity/skeleton/wither_skeleton",
            [64.0, 32.0],
        ),
        "zombie" => (data::ZOMBIE, "entity/zombie/zombie", [64.0, 64.0]),
        "creeper" => (data::CREEPER, "entity/creeper/creeper", [64.0, 32.0]),
        "dragon" => (data::DRAGON, "entity/enderdragon/dragon", [256.0, 256.0]),
        "piglin" => (data::PIGLIN, "entity/piglin/piglin", [64.0, 64.0]),
        "player" => (data::PLAYER, "entity/player/slim/steve", [64.0, 64.0]),
        _ => (data::SKELETON, "entity/skeleton/skeleton", [64.0, 32.0]),
    };
    let wall = name.contains("_wall_");
    let angle = if wall {
        180.0 - yaw(state)
    } else {
        -rotation(state)
    };
    let direction = match prop(state, "facing").unwrap_or("north") {
        "south" => [0.0, 0.0, 1.0],
        "west" => [-1.0, 0.0, 0.0],
        "east" => [1.0, 0.0, 0.0],
        _ => [0.0, 0.0, -1.0],
    };
    let origin = if wall {
        [8.0 - direction[0] * 4.0, 4.0, 8.0 - direction[2] * 4.0]
    } else {
        [8.0, 0.0, 8.0]
    };
    let root = Matrix::translate([0.0, -24.0, 0.0])
        .then(Matrix::scale([-1.0, 1.0, 1.0]))
        .then(Matrix::rotate([0.0, angle, 0.0]))
        .then(Matrix::translate(origin));
    let mut geometry = single(path, false);
    parts(&mut geometry.model, layer, atlas, 0, root, &|part| {
        let mut rotation = part.rotation;
        // Initial animation phase, not a fictional saved animation value.
        match (kind, part.name) {
            ("dragon", "jaw") => rotation[0] = -0.2f32.to_degrees(),
            ("piglin", "left_ear") => rotation[2] = 0.7f32.to_degrees(),
            ("piglin", "right_ear") => rotation[2] = -0.7f32.to_degrees(),
            _ => {}
        }
        (rotation, [0.0; 3])
    });
    geometry
}

fn statue_name(name: &str) -> bool {
    matches!(
        name.strip_prefix("waxed_").unwrap_or(name),
        "copper_golem_statue"
            | "exposed_copper_golem_statue"
            | "weathered_copper_golem_statue"
            | "oxidized_copper_golem_statue"
    )
}

fn dye(name: &str) -> Option<Rgba> {
    let rgb = match name {
        "white" => 0xf9fffe,
        "orange" => 0xf9801d,
        "magenta" => 0xc74ebd,
        "light_blue" => 0x3ab3da,
        "yellow" => 0xfed83d,
        "lime" => 0x80c71f,
        "pink" => 0xf38baa,
        "gray" => 0x474f52,
        "light_gray" => 0x9d9d97,
        "cyan" => 0x169c9c,
        "purple" => 0x8932b8,
        "blue" => 0x3c44aa,
        "brown" => 0x835432,
        "green" => 0x5e7c16,
        "red" => 0xb02e26,
        "black" => 0x1d1d21,
        _ => return None,
    };
    Some(Rgba::rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8))
}
