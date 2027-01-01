use super::*;
use crate::block_entity_registry::block_entity_owner;
use blockscope_mesh::{MeshLimits, SceneBlockView};

pub(super) fn is_paired_chest(state: &BlockStateKey) -> bool {
    state
        .properties
        .get("type")
        .is_some_and(|kind| kind != "single")
        // Use the registry union for the chest family; dispatch checks the saved version.
        && matches!(
            block_entity_owner(&state.name, 0),
            Some("minecraft:chest" | "minecraft:trapped_chest")
        )
}
pub(super) fn prepare(
    scene: &Scene,
    max_pages: usize,
) -> Result<Option<SceneBlockView<'_>>, EntityMeshError> {
    let needed = scene.regions.iter().any(|region| {
        let v = version(scene, region);
        region.block_entities.iter().any(|block| {
            dispatch_state(region, block, v).is_ok_and(|state| state.is_some_and(is_paired_chest))
        })
    });
    if !needed {
        return Ok(None);
    }
    SceneBlockView::new(
        scene,
        &MeshLimits {
            max_pages,
            ..MeshLimits::default()
        },
    )
    .map(Some)
    .map_err(|error| EntityMeshError::limit(error.to_string()))
}
pub(super) fn validate(
    output: &mut DetailOutput,
    view: Option<&SceneBlockView<'_>>,
    state: &BlockStateKey,
    world: [i64; 3],
) {
    if !is_paired_chest(state) {
        return;
    }
    let kind = state
        .properties
        .get("type")
        .map(String::as_str)
        .unwrap_or("single");
    let other_kind = match kind {
        "left" => "right",
        "right" => "left",
        _ => {
            output.diagnostic(
                INVALID_STATE,
                "type: double-chest half must be left or right",
            );
            return;
        }
    };
    let facing = state
        .properties
        .get("facing")
        .map(String::as_str)
        .unwrap_or("north");
    // ChestBlock.getConnectedDirection: LEFT uses facing.clockwise, RIGHT counterclockwise.
    let clockwise = match facing {
        "north" => [1, 0, 0],
        "south" => [-1, 0, 0],
        "east" => [0, 0, 1],
        "west" => [0, 0, -1],
        _ => {
            output.diagnostic(
                INVALID_STATE,
                "facing: double chest requires a horizontal direction",
            );
            return;
        }
    };
    let mut partner = world;
    for axis in 0..3 {
        let delta = if kind == "left" {
            clockwise[axis]
        } else {
            -clockwise[axis]
        };
        let Some(value) = partner[axis].checked_add(delta) else {
            output.diagnostic(
                MISSING_CONTEXT,
                "type: double-chest partner lies outside representable world coordinates",
            );
            return;
        };
        partner[axis] = value;
    }
    let Some(neighbor) = view.and_then(|view| view.resolve(partner)) else {
        output.diagnostic(MISSING_CONTEXT,"type: double-chest partner is outside the supplied scene; saved half geometry is retained");
        return;
    };
    if name(neighbor.state) != name(state)
        || neighbor
            .state
            .properties
            .get("facing")
            .map(String::as_str)
            .unwrap_or("north")
            != facing
        || neighbor.state.properties.get("type").map(String::as_str) != Some(other_kind)
    {
        output.diagnostic(INVALID_STATE,"type: double-chest partner has incompatible block type, facing, or half; saved half geometry is retained");
    }
}
