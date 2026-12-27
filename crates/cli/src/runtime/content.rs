use crate::CliError;
use blockscope_entity_mesh::{EntityContentOptions, RenderBounds, SceneRenderReport};
use blockscope_scene::Scene;

pub(crate) fn empty_render_report(
    scene: &Scene,
    content: EntityContentOptions,
) -> SceneRenderReport {
    SceneRenderReport {
        schema_version: 1,
        content,
        render_bounds: RenderBounds {
            min: scene.bounds.min,
            max_exclusive: scene.bounds.max_exclusive,
        },
        entities: Default::default(),
        resources: Default::default(),
        diagnostics: Vec::new(),
    }
}

pub(crate) fn note_ignored_block_entity_nbt(report: &mut SceneRenderReport, ignored: bool) {
    if ignored && report.content.include_block_entity_details {
        report.diagnostics.push(blockscope_entity_mesh::EntityMeshDiagnostic::new(
            "", "", None, 0, "BLOCK_ENTITY_NBT_IGNORED",
            "Block-entity details were requested, but --ignore-block-entity-nbt omitted their saved NBT.",
        ));
    }
}

/// The backend is known only after rendering, never during scene preparation.
pub(crate) fn render_report_json(
    report: &SceneRenderReport,
    backend: &str,
) -> Result<serde_json::Value, CliError> {
    let mut value = serde_json::to_value(report).map_err(CliError::internal)?;
    value["backendUsed"] = backend.into();
    Ok(value)
}

pub(crate) fn print_content_diagnostics(report: &SceneRenderReport) -> Result<(), CliError> {
    for diagnostic in &report.diagnostics {
        eprintln!(
            "render diagnostic: {}",
            serde_json::to_string(diagnostic).map_err(CliError::internal)?
        );
    }
    Ok(())
}
