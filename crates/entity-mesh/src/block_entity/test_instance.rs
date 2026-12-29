use super::{DetailOutput, INVALID_STATE, MISSING_CONTEXT, compound, integer, string};
use crate::{BoxSurface, Transform, box_quads};
use blockscope_entity::ModelBox;
use blockscope_mesh::{NO_TEXTURE, RenderLayer, Rgba};
use blockscope_nbt::{NbtCompound, NbtValue};

const FIRST_TEST_INSTANCE: i32 = 4325; // 1.21.5
const FIRST_SAVED_ERRORS: i32 = 4554; // 1.21.9

pub(super) fn visit(
    output: &mut DetailOutput,
    record: &NbtCompound,
    version: i32,
    original_origin: Option<[i32; 3]>,
    mut marker: impl FnMut(usize, [i32; 3], [i32; 3]) -> Result<(), crate::EntityMeshError>,
) -> Result<(), crate::EntityMeshError> {
    if version < FIRST_TEST_INSTANCE {
        return Ok(());
    }
    if let Some(data) = record.get("data") {
        diagnose_test_state(output, data);
    }
    if version < FIRST_SAVED_ERRORS {
        return Ok(());
    }

    let Some(errors) = record.get("errors") else {
        return Ok(());
    };
    let NbtValue::List(errors) = errors else {
        output.diagnostic(INVALID_STATE, "errors: expected a list of error markers");
        return Ok(());
    };

    let mut invalid_position = false;
    let mut invalid_label = false;
    let mut has_marker = false;
    for (index, error) in errors.values.iter().enumerate() {
        let Some(error) = compound(Some(error)) else {
            invalid_position = true;
            continue;
        };
        let Some(pos) = block_position(error.get("pos")) else {
            invalid_position = true;
            continue;
        };
        if !is_component(error.get("text")) {
            invalid_label = true;
            continue;
        }
        has_marker = true;
        if let Some(origin) = original_origin.filter(|_| output.visible) {
            marker(index, pos, origin)?;
        }
    }
    if invalid_position {
        output.diagnostic(INVALID_STATE, "errors[].pos: expected a block position");
    }
    if invalid_label {
        output.diagnostic(
            INVALID_STATE,
            "errors[].text: expected a saved text component",
        );
    }
    if has_marker {
        if original_origin.is_none() {
            output.diagnostic(
                MISSING_CONTEXT,
                "errors[].pos: original world origin is needed to place saved error markers",
            );
        } else {
            output.diagnostic(
                MISSING_CONTEXT,
                "errors[].text: error labels require the client camera-facing overlay",
            );
        }
    }
    Ok(())
}

pub(super) fn position(record: &NbtCompound, index: usize) -> Option<[i32; 3]> {
    let NbtValue::List(errors) = record.get("errors")? else {
        return None;
    };
    block_position(compound(errors.values.get(index))?.get("pos"))
}

fn diagnose_test_state(output: &mut DetailOutput, value: &NbtValue) {
    let Some(data) = compound(Some(value)) else {
        output.diagnostic(INVALID_STATE, "data: expected saved test state");
        return;
    };
    let Some(size) = block_position(data.get("size")) else {
        output.diagnostic(INVALID_STATE, "data.size: expected a three-axis size");
        return;
    };
    let status = string(data.get("status"));
    if !matches!(status, Some("cleared" | "running" | "finished")) {
        output.diagnostic(INVALID_STATE, "data.status: expected a test status");
        return;
    }
    if !matches!(
        string(data.get("rotation")),
        Some("none" | "clockwise_90" | "180" | "counterclockwise_90")
    ) || data.get("ignore_entities").and_then(number).is_none()
    {
        output.diagnostic(
            INVALID_STATE,
            "data: expected test rotation and ignore_entities",
        );
        return;
    }
    if size.into_iter().all(|axis| axis > 0) {
        output.diagnostic(
            MISSING_CONTEXT,
            "data.size: structure bounds require a game-master or spectator viewer",
        );
    }
    if matches!(status, Some("running" | "finished")) {
        output.diagnostic(
            MISSING_CONTEXT,
            "data.status: status beam requires client time and viewer context",
        );
    }
}

pub(super) fn error_fill(
    pos: [i32; 3],
    origin: [i32; 3],
    block_pos: [i64; 3],
) -> impl Iterator<Item = crate::EntityQuad> {
    // The saved position is in the source world, not relative to the test block.
    let offset = std::array::from_fn(|axis| {
        f64::from(pos[axis]) - f64::from(origin[axis]) - block_pos[axis] as f64
    });
    // Vanilla submits a solid unlit red gizmo with the default depth test.
    let marker = ModelBox {
        from: [0.0; 3],
        to: [1.0; 3],
        uv: [0.0; 2],
        uv_scale: [1.0; 2],
        visible_faces: [true; 6],
        texture: 0,
        inflate: 0.02,
        mirror: false,
        layer: None,
        visible_when: None,
    };
    let surface = BoxSurface {
        texture: NO_TEXTURE,
        color: Rgba::new(255, 0, 0, 95),
        layer: RenderLayer::Translucent,
    };
    let placement = Transform::translation(offset);
    box_quads(&marker, [1; 2], surface)
        .into_iter()
        .map(move |mut quad| {
            quad.shade = false;
            quad.transform(placement);
            quad
        })
}

fn block_position(value: Option<&NbtValue>) -> Option<[i32; 3]> {
    // BlockPos and Vec3i use the int-stream codec. For an oversized stream it
    // exposes the first three coordinates as a partial result to ValueInput.
    match value? {
        NbtValue::IntArray(values) => values.get(..3)?.try_into().ok(),
        NbtValue::LongArray(values) => {
            let [x, y, z, ..] = values.as_slice() else {
                return None;
            };
            Some([*x as i32, *y as i32, *z as i32])
        }
        NbtValue::ByteArray(values) => {
            let [x, y, z, ..] = values.as_slice() else {
                return None;
            };
            Some([*x, *y, *z].map(|axis| i32::from(axis as i8)))
        }
        NbtValue::List(list) => {
            let [x, y, z, ..] = list.values.as_slice() else {
                return None;
            };
            Some([number(x)?, number(y)?, number(z)?])
        }
        _ => None,
    }
}

fn number(value: &NbtValue) -> Option<i32> {
    match value {
        NbtValue::Float(value) => Some(*value as i32),
        NbtValue::Double(value) => Some(*value as i32),
        _ => integer(Some(value)).map(|value| value as i32),
    }
}

// Validate the required component content without building text geometry or
// retaining label contents. Styles do not affect the fill; the vanilla loader
// retains its component partial result when a style field is malformed.
fn is_component(value: Option<&NbtValue>) -> bool {
    match value {
        Some(NbtValue::String(_)) => true,
        Some(NbtValue::List(list)) => list.values.iter().any(|child| is_component(Some(child))),
        Some(NbtValue::Compound(data)) => {
            let has_string = |field| string(data.get(field)).is_some();
            let has_score = || {
                compound(data.get("score")).is_some_and(|score| {
                    string(score.get("name")).is_some() && string(score.get("objective")).is_some()
                })
            };
            let has_nbt =
                || has_string("nbt") && ["block", "entity", "storage"].into_iter().any(has_string);
            match data.get("type") {
                None => {
                    ["text", "translate", "keybind", "selector"]
                        .into_iter()
                        .any(has_string)
                        || has_score()
                        || has_nbt()
                }
                Some(NbtValue::String(kind)) => match kind.as_str() {
                    "text" | "translatable" | "keybind" | "selector" => {
                        has_string(if kind == "translatable" {
                            "translate"
                        } else {
                            kind
                        })
                    }
                    "score" => has_score(),
                    "nbt" => has_nbt(),
                    _ => false,
                },
                _ => false,
            }
        }
        _ => false,
    }
}
