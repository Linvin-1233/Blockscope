use crate::CliError;
use blockscope_scene::Scene;

fn check_scene(s: &Scene) -> Result<(), CliError> {
    blockscope_render::dda::check_scene(s).map_err(|e| CliError::input(e.to_string()))
}

fn validate_options(
    args: &super::RenderArgs,
    terminal: bool,
    views: usize,
) -> Result<(), CliError> {
    let conflict = if args.precision != "exact" {
        Some("--precision")
    } else if !matches!(args.stream_mesh, super::StreamMeshMode::Auto) {
        Some("--stream-mesh")
    } else if args.mesh.greedy_mesh {
        Some("--greedy-mesh")
    } else if args.mesh.quantize_mesh {
        Some("--quantize-mesh")
    } else if terminal {
        Some("--terminal")
    } else if args.no_file {
        Some("--no-file")
    } else if views != 1 {
        Some("--views")
    } else {
        None
    };
    if let Some(flag) = conflict {
        return Err(CliError::input(format!(
            "INVALID_RENDER_OPTIONS: --backend dda conflicts with {flag}"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use blockscope_scene::{BlockEntity, BlockStateKey, PackedIndices, Region, Scene};
    fn simple() -> Scene {
        let region = Region {
            name: "demo".into(),
            origin: [0; 3],
            size: [1; 3],
            data_version: 3700,
            palette: vec![BlockStateKey::simple("minecraft:stone")],
            states: PackedIndices::from_values(2, &[0]).unwrap(),
            entities: vec![],
            block_entities: vec![],
            pending_fluid_tick_count: 0,
            pending_block_tick_count: 0,
        };
        Scene::new(Default::default(), vec![region], vec![]).unwrap()
    }
    #[test]
    fn reject_any_retained_block_entity_before_indexing() {
        let mut s = simple();
        assert!(check_scene(&s).is_ok());
        s.regions[0].block_entities.push(BlockEntity {
            id: "unknown".into(),
            local_pos: [0; 3],
            data: Default::default(),
        });
        let e = check_scene(&s).unwrap_err();
        assert!(e.message.contains("block_entity") && e.message.contains("--stream-mesh off"));
    }
}
