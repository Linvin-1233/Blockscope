use super::HEIGHT;
use crate::error::{Error, Result};
use blockscope_entity::ModelPart;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Debug, Deserialize)]
pub(super) struct RawLayer {
    #[serde(rename = "textureWidth")]
    pub(super) texture_width: u32,
    #[serde(rename = "textureHeight")]
    pub(super) texture_height: u32,
    pub(super) parts: Vec<RawPart>,
}

#[derive(Debug, Deserialize)]
pub(super) struct RawPart {
    pub(super) name: String,
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) z: f64,
    #[serde(rename = "xRot")]
    pub(super) x_rot: f64,
    #[serde(rename = "yRot")]
    pub(super) y_rot: f64,
    #[serde(rename = "zRot")]
    pub(super) z_rot: f64,
    #[serde(rename = "xScale", default = "one")]
    pub(super) x_scale: f64,
    #[serde(rename = "yScale", default = "one")]
    pub(super) y_scale: f64,
    #[serde(rename = "zScale", default = "one")]
    pub(super) z_scale: f64,
    #[serde(default)]
    pub(super) boxes: Vec<RawBox>,
    #[serde(default)]
    pub(super) children: Vec<RawPart>,
}

#[derive(Debug, Deserialize)]
pub(super) struct RawBox {
    pub(super) origin: [f64; 3],
    pub(super) dimensions: [f64; 3],
    pub(super) grow: [f64; 3],
    pub(super) mirror: bool,
    pub(super) u: f64,
    pub(super) v: f64,
    #[serde(rename = "uScale", default = "one")]
    pub(super) u_scale: f64,
    #[serde(rename = "vScale", default = "one")]
    pub(super) v_scale: f64,
    #[serde(default)]
    pub(super) faces: Option<Vec<String>>,
}

fn visible_faces(raw: &RawBox) -> Result<[bool; 6]> {
    let Some(faces) = &raw.faces else {
        return Ok([true; 6]);
    };
    let directions = ["up", "down", "north", "south", "west", "east"];
    if faces
        .iter()
        .any(|face| !directions.contains(&face.as_str()))
    {
        return Err(Error::message("invalid CubeDefinition face mask"));
    }
    Ok(directions.map(|direction| faces.iter().any(|face| face == direction)))
}

fn one() -> f64 {
    1.0
}

#[derive(Debug, Clone)]
pub(super) struct NormalizedPart {
    pub(super) pivot: [f64; 3],
    pub(super) rotation: [f64; 3],
    pub(super) boxes: Vec<NormalizedBox>,
}

#[derive(Debug, Clone)]
pub(super) struct NormalizedBox {
    pub(super) from: [f64; 3],
    pub(super) to: [f64; 3],
    pub(super) uv: [f64; 2],
    pub(super) uv_scale: [f64; 2],
    pub(super) visible_faces: [bool; 6],
    pub(super) inflate: f64,
    pub(super) mirror: bool,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct RootTransform {
    pub(super) scale: [f64; 3],
    pub(super) translation: [f64; 3],
    pub(super) height: f64,
}

impl RootTransform {
    pub(super) fn from_layer(dump: &RawLayer) -> Result<Self> {
        if dump.parts.len() != 1 {
            return Err(Error::message("normalizer requires exactly one root part"));
        }
        let Some(root) = dump.parts.first() else {
            return Err(Error::message("model dump has no root part"));
        };
        if !root.boxes.is_empty() {
            return Err(Error::message(
                "root boxes are not supported by the normalizer",
            ));
        }
        if root.x_rot != 0.0 || root.y_rot != 0.0 || root.z_rot != 0.0 {
            return Err(Error::message(format!(
                "root rotation is not supported by the normalizer: {} / {} / {}",
                root.x_rot, root.y_rot, root.z_rot
            )));
        }
        let scale = [root.x_scale, root.y_scale, root.z_scale];
        let translation = [root.x, root.y, root.z];
        Ok(Self {
            scale,
            translation,
            height: scale[1] * HEIGHT + translation[1],
        })
    }
}

pub(super) fn normalize_layer(
    dump: &RawLayer,
    inflate_offset: f64,
) -> Result<BTreeMap<String, NormalizedPart>> {
    let root = RootTransform::from_layer(dump)?;
    let mut out = BTreeMap::new();
    for part in &dump.parts {
        for child in &part.children {
            normalize_part(child, [0.0; 3], "", root, inflate_offset, &mut out)?;
        }
    }
    Ok(out)
}

fn normalize_part(
    part: &RawPart,
    raw_parent: [f64; 3],
    prefix: &str,
    root: RootTransform,
    inflate_offset: f64,
    out: &mut BTreeMap<String, NormalizedPart>,
) -> Result<()> {
    if [part.x_scale, part.y_scale, part.z_scale] != [1.0; 3] {
        return Err(Error::message(format!(
            "non-root scale is not supported by the normalizer: {}",
            part.name
        )));
    }
    let raw = [
        raw_parent[0] + part.x,
        raw_parent[1] + part.y,
        raw_parent[2] + part.z,
    ];
    let pivot = [
        root.scale[0] * raw[0] + root.translation[0],
        root.scale[1] * raw[1] + root.translation[1],
        root.scale[2] * raw[2] + root.translation[2],
    ];
    let pivot = [pivot[0], root.height - pivot[1], pivot[2]];
    let path = if prefix.is_empty() {
        part.name.clone()
    } else {
        format!("{prefix}/{}", part.name)
    };

    let mut boxes = Vec::with_capacity(part.boxes.len());
    for raw_box in &part.boxes {
        if [raw_box.u_scale, raw_box.v_scale]
            .iter()
            .any(|value| !value.is_finite() || *value <= 0.0)
        {
            return Err(Error::message(format!(
                "invalid UV atlas multiplier on part {path}"
            )));
        }
        if root.scale != [1.0; 3] {
            return Err(Error::message(format!(
                "root scale on part {path} requires independent UV dimensions before it can be audited"
            )));
        }
        let grow = uniform_grow(&raw_box.grow, &path)?;
        let raw_x = raw[0] + raw_box.origin[0];
        let raw_y = raw[1] + raw_box.origin[1];
        let raw_z = raw[2] + raw_box.origin[2];
        let from = [
            root.scale[0] * raw_x + root.translation[0],
            root.height - (root.scale[1] * (raw_y + raw_box.dimensions[1]) + root.translation[1]),
            root.scale[2] * raw_z + root.translation[2],
        ];
        let to = [
            root.scale[0] * (raw_x + raw_box.dimensions[0]) + root.translation[0],
            root.height - (root.scale[1] * raw_y + root.translation[1]),
            root.scale[2] * (raw_z + raw_box.dimensions[2]) + root.translation[2],
        ];
        boxes.push(NormalizedBox {
            from,
            to,
            uv: [raw_box.u, raw_box.v],
            uv_scale: [raw_box.u_scale, raw_box.v_scale],
            visible_faces: visible_faces(raw_box)?,
            inflate: grow + inflate_offset,
            mirror: raw_box.mirror,
        });
    }

    let previous = out.insert(
        path.clone(),
        NormalizedPart {
            pivot,
            rotation: [
                radians_to_degrees(-part.x_rot),
                radians_to_degrees(part.y_rot),
                radians_to_degrees(-part.z_rot),
            ],
            boxes,
        },
    );
    if previous.is_some() {
        return Err(Error::message(format!("duplicate part path: {path}")));
    }

    for child in &part.children {
        normalize_part(child, raw, &path, root, inflate_offset, out)?;
    }
    Ok(())
}

fn uniform_grow(grow: &[f64; 3], path: &str) -> Result<f64> {
    let min = grow.iter().copied().fold(f64::INFINITY, f64::min);
    let max = grow.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if (max - min).abs() > 1e-9 {
        return Err(Error::message(format!(
            "non-uniform cube grow on part {path}: {grow:?}"
        )));
    }
    Ok(max)
}

fn radians_to_degrees(value: f64) -> f64 {
    let degrees = value.to_degrees();
    if degrees.abs() < 1e-9 { 0.0 } else { degrees }
}

#[derive(Debug)]
pub(super) struct TargetPart {
    pub(super) pivot: [f64; 3],
    pub(super) rotation: [f64; 3],
    pub(super) scale: [f64; 3],
    pub(super) boxes: Vec<TargetBox>,
}

#[derive(Debug, Clone)]
pub(super) struct TargetBox {
    pub(super) texture: usize,
    pub(super) from: [f64; 3],
    pub(super) to: [f64; 3],
    pub(super) uv: [f64; 2],
    pub(super) uv_scale: [f64; 2],
    pub(super) visible_faces: [bool; 6],
    pub(super) inflate: f64,
    pub(super) mirror: bool,
}

pub(super) fn flatten_target(
    parts: &[ModelPart],
    prefix: &str,
    out: &mut BTreeMap<String, TargetPart>,
) {
    for part in parts {
        let path = if prefix.is_empty() {
            part.name.clone()
        } else {
            format!("{prefix}/{}", part.name)
        };
        out.insert(
            path.clone(),
            TargetPart {
                pivot: part.pivot.map(f64::from),
                rotation: part.rotation.map(f64::from),
                scale: part.scale.map(f64::from),
                boxes: part
                    .boxes
                    .iter()
                    .map(|model_box| TargetBox {
                        texture: model_box.texture,
                        from: model_box.from.map(f64::from),
                        to: model_box.to.map(f64::from),
                        uv: model_box.uv.map(f64::from),
                        uv_scale: model_box.uv_scale.map(f64::from),
                        visible_faces: model_box.visible_faces,
                        inflate: f64::from(model_box.inflate),
                        mirror: model_box.mirror,
                    })
                    .collect(),
            },
        );
        flatten_target(&part.children, &path, out);
    }
}
