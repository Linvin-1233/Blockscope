use crate::CliError;
use blockscope_scene::Scene;

#[cfg(test)]
fn check_scene(s: &Scene) -> Result<(), CliError> {
    blockscope_render::dda::check_scene(s).map_err(|e| CliError::input(e.to_string()))
}

pub(super) fn validate_options(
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
    } else if args.terminal_protocol.is_some() {
        Some("--terminal-protocol")
    } else if args.terminal_width.is_some() {
        Some("--terminal-width")
    } else if args.terminal_height.is_some() {
        Some("--terminal-height")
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

pub(super) fn run(
    args: &super::RenderArgs,
    scene: &Scene,
    options: &blockscope_render::RenderOptions,
    parse_ms: f64,
    mut summary: super::summary::Summary,
    output: &std::path::Path,
    (materials, label): (Option<blockscope_material::MaterialSet>, String),
) -> Result<(), CliError> {
    use blockscope_mesh::ColorBlockCatalog;
    use blockscope_render::{
        band::{BandLayout, png_rows},
        dda::{DdaError, DdaLimits, DdaRenderer},
    };
    use std::time::Instant;
    if args.limits.ignore_block_entity_nbt {
        eprintln!("warning: --ignore-block-entity-nbt omits block entities and sign text");
    }
    let layout = BandLayout::new(options, args.band_rows.unwrap_or(options.height.min(64)))?;
    let force = args.limits.force_limits;
    let limits = DdaLimits::from_mesh(&crate::mesh_limits(force), force)?;
    let error = |e: DdaError| CliError::input(e.to_string());
    let start = Instant::now();
    let content = args.content.options();
    let snapshot = materials
        .as_ref()
        .map(|m| crate::material_snapshot(scene, m, args.content.options()));
    let colors = if snapshot.is_none() {
        let catalog = ColorBlockCatalog::new().map_err(CliError::internal)?;
        Some(catalog.snapshot(scene.regions.iter().flat_map(|r| r.palette.iter().cloned())))
    } else {
        None
    };
    let has_records = blockscope_entity_mesh::has_supplemental_geometry(scene, content);
    let (entities, resources) = if has_records {
        let prepared = crate::runtime::build_scene_entity_mesh(
            scene,
            materials.as_ref(),
            snapshot.as_ref(),
            &crate::mesh_limits(force),
            content,
        )?;
        (Some(prepared.mesh), prepared.resources)
    } else {
        (None, Default::default())
    };
    let base_bounds = if blockscope_entity_mesh::requires_prepared_bounds(scene) {
        blockscope_entity_mesh::static_block_render_bounds(scene)
            .map_err(|error| CliError::input(error.to_string()))?
    } else {
        scene.bounds
    };
    let render_bounds =
        entities
            .as_ref()
            .map_or(base_bounds, |entities| blockscope_scene::Bounds {
                min: std::array::from_fn(|axis| {
                    base_bounds.min[axis].min(entities.bounds.min[axis])
                }),
                max_exclusive: std::array::from_fn(|axis| {
                    base_bounds.max_exclusive[axis].max(entities.bounds.max_exclusive[axis])
                }),
            });
    let mut options = options.clone();
    options.render_bounds = Some(render_bounds);
    let textures = entities
        .as_ref()
        .map(|e| &e.textures)
        .or_else(|| snapshot.as_ref().map(|s| s.textures()));
    let pages = entities.as_ref().map(|e| e.pages.as_slice()).unwrap_or(&[]);
    let supplemental_geometry = pages.iter().any(|page| !page.quads.is_empty());
    let mut report = crate::empty_render_report(scene, content);
    report.render_bounds = render_bounds.into();
    report.resources = resources;
    if !has_records && let Some(snapshot) = &snapshot {
        report.resources.materials = snapshot.diagnostics().clone();
        report.resources.missing_texture_paths = snapshot.textures().missing_paths().to_vec();
    }
    if let Some(entities) = &entities {
        report.entities = entities.statistics.clone();
        report.diagnostics = entities.diagnostics.clone();
    }
    crate::note_ignored_block_entity_nbt(&mut report, args.limits.ignore_block_entity_nbt);
    let materials_ms = start.elapsed().as_secs_f64() * 1000.;
    let start = Instant::now();
    let renderer = match &snapshot {
        Some(s) => DdaRenderer::new_with_supplement(scene, s, textures, &options, limits, pages),
        None => DdaRenderer::new_with_supplement(
            scene,
            colors.as_ref().expect("color snapshot"),
            textures,
            &options,
            limits,
            pages,
        ),
    }
    .map_err(error)?;
    let prepare_ms = start.elapsed().as_secs_f64() * 1000.;
    let start = Instant::now();
    summary.draw = start;
    let (stats, output) = super::output::atomic_output(output, args.output.is_some(), |file| {
        renderer.render(png_rows(file, layout)?).map_err(error)
    })?;
    let render_ms = start.elapsed().as_secs_f64() * 1000.;
    let finished = Instant::now();
    let total_ms = (finished - summary.started).as_secs_f64() * 1000.;
    let png_ms = stats.encode_time.as_secs_f64() * 1000.;
    #[cfg(feature = "diagnostics")]
    if std::env::var_os("BLOCKSCOPE_COMPARE").is_some() {
        let mem = blockscope_render::probe_process_memory();
        eprintln!(
            "comparison {}",
            serde_json::json!({"peakBytes":mem.peak_bytes,"source":mem.source,"parseMs":parse_ms,"materialsMs":materials_ms,"prepareMs":prepare_ms,"renderMs":render_ms-png_ms,"pngMs":png_ms,"commitMs":total_ms})
        );
    }
    if std::env::var_os("BLOCKSCOPE_STREAM_TIMING").is_some() {
        eprintln!(
            "dda parse_ms={parse_ms:.3} materials_ms={materials_ms:.3} prepare_ms={prepare_ms:.3} render_and_png_ms={render_ms:.3} png_ms={png_ms:.3} total_ms={total_ms:.3} peak_bytes={} pixel_bytes={}",
            stats.peak_bytes, stats.peak_pixel_bytes
        );
    }
    if args.json {
        println!(
            "{}",
            serde_json::json!({
              "output":output.display().to_string(),
              "renderReport":crate::render_report_json(&report, "dda")?,
              "backendUsed":"dda","supplementalGeometry":supplemental_geometry,"width":options.width,"height":options.height,"supersample":options.supersample,"bandRows":layout.rows(),
              "ignoredBlockEntityNbt":args.limits.ignore_block_entity_nbt,"rays":stats.rays,"sectionsSkipped":stats.sections_skipped,
              "cellsVisited":stats.cells_visited,"indexBytes":stats.index_bytes,"subcellsSkipped":stats.subcells_skipped,
              "peakWorkingBytes":stats.peak_bytes,"peakPixelBytes":stats.peak_pixel_bytes
            })
        );
    } else {
        crate::print_content_diagnostics(&report)?;
        super::summary::missing(&report, args.verbose);
        if !args.verbose {
            summary.print(
                args,
                std::iter::once(output.as_path()),
                None,
                &label,
                finished,
            );
            return Ok(());
        }
        println!("textures: {label}");
        println!(
            "backend: dda (experimental CPU)\noutput: {}\nsize: {}x{}\nband rows: {}\nrays: {}\nindex bytes: {}",
            output.display(),
            options.width,
            options.height,
            layout.rows(),
            stats.rays,
            stats.index_bytes
        );
        if let Some(s) = &snapshot {
            let d = s.diagnostics();
            println!(
                "materials: {} missing models, {} missing textures",
                d.missing_models, d.missing_textures
            );
        }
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
