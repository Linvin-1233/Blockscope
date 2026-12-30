use super::{
    ApiError, MAX_DECOMPRESSED_BYTES, MAX_DIMENSION, MAX_INPUT_BYTES, MAX_MESH_PAGES,
    MAX_MESH_QUADS, MAX_MESH_VERTICES, MAX_NBT_BYTES, MAX_PIXELS, MAX_SUPERSAMPLED_PIXELS,
    MAX_TOTAL_VOLUME,
};
use crate::query::{QueryOptions, ResponseFormat};
use blockscope_core::{DecodeLimits, LitematicFile, LitematicLimits};
use blockscope_entity_mesh::{
    EntityContentOptions, ScenePreparationOptions, SceneRenderReport, prepare_scene_stream,
};
use blockscope_material::MaterialSet;
use blockscope_mesh::{MeshLimits, Rgba};
use blockscope_render::{
    Background, LightingProfile, RenderBackend, RenderOptions, StreamingRenderer, write_png,
};
use blockscope_scene::Scene;
use serde::Serialize;
use std::io::{self, Write};
use std::ops::ControlFlow;

// Leave room in the 128 MiB isolate for retained NBT, mesh batches, raster tiles and
// compressed pack bytes. This is aggregate decoded base/entity/item/text RGBA.
pub(super) const MAX_TEXTURE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_PNG_BYTES: usize = 8 * 1024 * 1024;
const MAX_REPORT_BYTES: usize = 1024 * 1024;

pub(super) struct PreparedRender {
    pub scene: Scene,
    pub options: RenderOptions,
    pub mesh_limits: MeshLimits,
    pub content: EntityContentOptions,
    pub format: ResponseFormat,
}

pub(super) enum RenderResponse {
    Png(Vec<u8>),
    Report(Vec<u8>),
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WorkerRenderReport<'a> {
    #[serde(flatten)]
    preparation: &'a SceneRenderReport,
    backend: RenderBackend,
}

pub(super) fn prepare_render(
    input: &[u8],
    query: &QueryOptions,
) -> Result<PreparedRender, ApiError> {
    let width = query.width.unwrap_or(512);
    let height = query.height.unwrap_or(512);
    if width == 0 || height == 0 || width > MAX_DIMENSION || height > MAX_DIMENSION {
        return Err(ApiError::bad_request(format!(
            "width and height must be between 1 and {MAX_DIMENSION}"
        )));
    }
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(ApiError::bad_request(format!(
            "width * height must not exceed {MAX_PIXELS}"
        )));
    }
    let supersample = query.supersample.unwrap_or(1);
    if !(1..=2).contains(&supersample) {
        return Err(ApiError::bad_request("supersample must be 1 or 2"));
    }
    let background = match query.background.as_deref() {
        None | Some("transparent") => Background::Transparent,
        Some(value) => Background::Solid(Rgba::from_hex(value).map_err(ApiError::bad_request)?),
    };
    let lighting = match query.lighting.as_deref() {
        None => LightingProfile::SimpleAoV1,
        Some(value) => LightingProfile::parse(value)
            .ok_or_else(|| ApiError::bad_request(format!("unknown lighting profile '{value}'")))?,
    };
    let options = RenderOptions {
        width,
        height,
        yaw: query.yaw.unwrap_or(45.0),
        elevation: query.elevation.unwrap_or(30.0),
        background,
        lighting,
        supersample,
        threads: 1,
        backend: RenderBackend::Cpu,
        max_pixels: MAX_PIXELS,
        max_supersampled_pixels: MAX_SUPERSAMPLED_PIXELS,
        ..RenderOptions::default()
    };
    options.validate().map_err(ApiError::from_render)?;
    let decode_limits = DecodeLimits {
        max_input_bytes: MAX_INPUT_BYTES,
        max_decompressed_bytes: MAX_DECOMPRESSED_BYTES,
        max_total_bytes: MAX_NBT_BYTES,
        ignore_block_entity_nbt: false,
        ..DecodeLimits::default()
    };
    let scene_limits = LitematicLimits {
        max_volume_per_region: MAX_TOTAL_VOLUME,
        max_total_volume: MAX_TOTAL_VOLUME,
        ..LitematicLimits::default()
    };
    let file = LitematicFile::parse_bytes(input, &decode_limits, &scene_limits)
        .map_err(ApiError::from_litematic)?;
    let scene = file.into_render_scene().map_err(ApiError::from_litematic)?;
    Ok(PreparedRender {
        scene,
        options,
        mesh_limits: MeshLimits {
            max_pages: MAX_MESH_PAGES,
            max_quads: MAX_MESH_QUADS,
            max_vertices: MAX_MESH_VERTICES,
        },
        content: query.content(),
        format: query.format.unwrap_or_default(),
    })
}

pub(super) fn render_response(
    prepared: PreparedRender,
    materials: Option<&MaterialSet>,
) -> Result<RenderResponse, ApiError> {
    let PreparedRender {
        scene,
        mut options,
        mesh_limits,
        content,
        format,
    } = prepared;
    // Scope the prepared scene so its snapshots are released before encoding.
    let (output, report) = {
        // Keep only compressed source data in the isolate cache. Decoded models
        // and textures belong to this request's 8 MiB budget.
        let request_materials = materials
            .map(|materials| {
                let source = materials.source().fork().map_err(ApiError::from_material)?;
                MaterialSet::open(source).map_err(ApiError::from_material)
            })
            .transpose()?;
        let budget = request_materials
            .as_ref()
            .map(|m| m.source().texture_budget_scope(MAX_TEXTURE_BYTES));
        let prepared = prepare_scene_stream(
            &scene,
            request_materials.as_ref(),
            &mesh_limits,
            ScenePreparationOptions {
                content,
                threads: 1,
                max_texture_bytes: MAX_TEXTURE_BYTES,
                ..ScenePreparationOptions::default()
            },
        )
        .map_err(ApiError::from_preparation)?;
        drop(request_materials);

        options.render_bounds = Some(prepared.render_bounds);
        let mut renderer = StreamingRenderer::new(&scene, &options, Some(&prepared.textures))
            .map_err(ApiError::from_render)?;
        // The sink owns each batch until rasterization completes.
        let flow = prepared
            .try_stream_pages(None, |pages| match renderer.render_pages(&pages) {
                Ok(()) => ControlFlow::Continue(()),
                Err(error) => ControlFlow::Break(error),
            })
            .map_err(ApiError::from_preparation)?;
        if let ControlFlow::Break(error) = flow {
            return Err(ApiError::from_render(error));
        }
        let output = renderer.finish();
        if let Some(budget) = budget {
            budget.check().map_err(ApiError::from_material)?;
        }
        (output.map_err(ApiError::from_render)?, prepared.report)
    };
    drop(scene);
    match format {
        ResponseFormat::Png => {
            // A successful PNG must also have a complete, retrievable report.
            // Release the bounded JSON before allocating the PNG output.
            drop(encode_report(&report, output.statistics.backend_used)?);
            drop(report);
            let mut bytes = BoundedOutput::new(MAX_PNG_BYTES);
            let result = write_png(&output, &mut bytes);
            if bytes.exceeded {
                return Err(ApiError::output_limit("PNG exceeds the 8 MiB output limit"));
            }
            result.map_err(ApiError::from_render)?;
            Ok(RenderResponse::Png(bytes.bytes))
        }
        ResponseFormat::Report => {
            let backend = output.statistics.backend_used;
            drop(output);
            encode_report(&report, backend).map(RenderResponse::Report)
        }
    }
}

fn encode_report(report: &SceneRenderReport, backend: RenderBackend) -> Result<Vec<u8>, ApiError> {
    let mut bytes = BoundedOutput::new(MAX_REPORT_BYTES);
    let result = serde_json::to_writer(
        &mut bytes,
        &WorkerRenderReport {
            preparation: report,
            backend,
        },
    );
    if bytes.exceeded {
        return Err(ApiError::output_limit(
            "render report exceeds the 1 MiB output limit",
        ));
    }
    result.map_err(|error| ApiError::internal(format!("cannot encode render report: {error}")))?;
    Ok(bytes.bytes)
}

struct BoundedOutput {
    bytes: Vec<u8>,
    maximum: usize,
    exceeded: bool,
}

impl BoundedOutput {
    fn new(maximum: usize) -> Self {
        Self {
            bytes: Vec::new(),
            maximum,
            exceeded: false,
        }
    }
}

// Bound allocations as well as payload length when chunks are unevenly sized.
pub(super) fn append_with_limit(output: &mut Vec<u8>, bytes: &[u8], maximum: usize) -> bool {
    let required = output.len().saturating_add(bytes.len());
    if required > maximum {
        return false;
    }
    if required > output.capacity() {
        let capacity = output
            .capacity()
            .max(4096)
            .saturating_mul(2)
            .min(maximum)
            .max(required);
        output.reserve_exact(capacity - output.len());
    }
    output.extend_from_slice(bytes);
    true
}

impl Write for BoundedOutput {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if !append_with_limit(&mut self.bytes, bytes, self.maximum) {
            self.exceeded = true;
            return Err(io::Error::other("output byte limit exceeded"));
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_limit_rejects_without_truncating_success() {
        let mut output = BoundedOutput::new(4);
        output.write_all(&[1, 2, 3, 4]).unwrap();
        assert!(output.write_all(&[5]).is_err());
        assert!(output.exceeded);
        assert_eq!(output.bytes, [1, 2, 3, 4]);
    }

    #[test]
    fn oversized_reports_fail_instead_of_truncating_diagnostics() {
        let report = SceneRenderReport {
            schema_version: 1,
            content: EntityContentOptions::default(),
            render_bounds: blockscope_entity_mesh::RenderBounds {
                min: [0; 3],
                max_exclusive: [1; 3],
            },
            entities: Default::default(),
            diagnostics: vec![blockscope_entity_mesh::EntityMeshDiagnostic::new(
                "main",
                "example:unknown",
                None,
                0,
                "ENTITY_MESH_UNKNOWN_ENTITY",
                "x".repeat(MAX_REPORT_BYTES),
            )],
            resources: Default::default(),
        };
        let error = encode_report(&report, RenderBackend::Cpu).unwrap_err();
        assert_eq!(
            (error.status, error.code.as_str()),
            (413, "OUTPUT_LIMIT_EXCEEDED")
        );
    }
}
