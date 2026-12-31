use super::*;
use blockscope_core::LitematicFile;
use blockscope_entity_mesh::{
    EntityContentOptions, PreparedSceneStream, ScenePreparationOptions, SceneRenderReport,
};
use blockscope_material::TextureSet;
use blockscope_mesh::Mesh;
use blockscope_scene::{Bounds, Scene, sha256};
use std::sync::Arc;

#[derive(Clone)]
pub(super) struct CachedScene {
    pub hash: String,
    pub scene: Arc<Scene>,
    content: EntityContentOptions,
    full_mesh: Option<CachedMesh>,
    pub stream: Option<Arc<PreparedSceneStream<'static>>>,
    fixed_bytes: u64,
}

#[derive(Clone)]
pub(super) struct CachedMesh {
    pub mesh: Arc<Mesh>,
    pub textures: Arc<TextureSet>,
    pub render_bounds: Bounds,
    pub report: Arc<SceneRenderReport>,
}

impl CachedScene {
    pub(super) fn preparation_options(
        &self,
        context: &ServeContext,
        threads: u32,
    ) -> ScenePreparationOptions {
        ScenePreparationOptions {
            threads,
            mesh: context.mesh_options,
            content: self.content,
            ..Default::default()
        }
    }
}

pub(super) fn load_input(
    request: &RenderRequest,
    cache: &mut [CachedScene],
    context: &ServeContext,
) -> Result<(CachedScene, f64, bool), CliError> {
    let content = request.content(context);
    // The supervisor identifies inputs by hash; a hit must not re-read the path.
    if let Some(entry) = request
        .input
        .hash
        .as_deref()
        .and_then(|hash| get_cached(cache, hash, content))
    {
        return Ok((entry, 0.0, true));
    }

    let limits = crate::decode_limits(context.force_limits, context.ignore_block_entity_nbt);
    let input = crate::read_file_limited(&request.input.path, limits.max_input_bytes)?;
    let hash = sha256(&input).to_hex();
    if let Some(expected) = &request.input.hash
        && !hash.eq_ignore_ascii_case(expected)
    {
        return Err(CliError::input(format!(
            "INPUT_HASH_MISMATCH: expected {expected}, got {hash}"
        )));
    }
    if let Some(entry) = get_cached(cache, &hash, content) {
        return Ok((entry, 0.0, true));
    }

    let parse_started = Instant::now();
    let file =
        LitematicFile::parse_bytes(&input, &limits, &crate::scene_limits(context.force_limits))
            .map_err(CliError::from)?;
    let scene = Arc::new(file.into_render_scene().map_err(CliError::from)?);
    let parse_ms = parse_started.elapsed().as_secs_f64() * 1000.0;
    Ok((
        CachedScene {
            hash,
            scene,
            content,
            full_mesh: None,
            stream: None,
            fixed_bytes: 0,
        },
        parse_ms,
        false,
    ))
}

pub(super) fn load_full_mesh(
    entry: &mut CachedScene,
    cache: &mut Vec<CachedScene>,
    context: &mut ServeContext,
    threads: u32,
) -> Result<(CachedMesh, f64), CliError> {
    if let Some(full_mesh) = &entry.full_mesh {
        return Ok((full_mesh.clone(), 0.0));
    }
    let options = entry.preparation_options(context, threads);
    let mesh_started = Instant::now();
    let prepared = context
        .with_request_materials(|context, materials| {
            blockscope_entity_mesh::prepare_scene_mesh(
                &entry.scene,
                materials,
                &context.mesh_limits,
                options,
                None,
            )
        })
        .map_err(|error| CliError::input(error.to_string()))?;
    let mesh_ms = mesh_started.elapsed().as_secs_f64() * 1000.0;
    let mut report = prepared.report;
    crate::note_ignored_block_entity_nbt(&mut report, context.ignore_block_entity_nbt);
    let full_mesh = CachedMesh {
        mesh: Arc::new(prepared.mesh),
        textures: Arc::new(prepared.textures),
        render_bounds: prepared.render_bounds,
        report: Arc::new(report),
    };
    entry.full_mesh = Some(full_mesh.clone());
    cache_insert(cache, entry, context);
    Ok((full_mesh, mesh_ms))
}

fn fixed_cache_bytes(entry: &CachedScene) -> u64 {
    let scene_bytes = entry
        .scene
        .heap_bytes()
        .saturating_add(std::mem::size_of::<CachedScene>() as u64);
    let mesh = entry.full_mesh.as_ref().map_or(0, |m| {
        m.mesh.heap_bytes().saturating_add(report_bytes(&m.report))
    });
    let stream = entry.stream.as_ref().map_or(0, |s| {
        s.index_bytes().saturating_add(report_bytes(&s.report))
    });
    scene_bytes.saturating_add(mesh).saturating_add(stream)
}

fn report_bytes(report: &SceneRenderReport) -> u64 {
    let diagnostics_bytes = report.diagnostics.iter().fold(0u64, |bytes, diagnostic| {
        bytes
            .saturating_add(diagnostic.region.capacity() as u64)
            .saturating_add(diagnostic.entity_id.capacity() as u64)
            .saturating_add(diagnostic.message.capacity() as u64)
            .saturating_add(diagnostic.variant_id.as_ref().map_or(0, |id| id.capacity()) as u64)
    });
    (std::mem::size_of_val(report) as u64)
        .saturating_add(
            (report.diagnostics.capacity() as u64).saturating_mul(std::mem::size_of::<
                blockscope_entity_mesh::EntityMeshDiagnostic,
            >() as u64),
        )
        .saturating_add(diagnostics_bytes)
        .saturating_add(
            (report.resources.missing_texture_paths.capacity() as u64)
                .saturating_mul(std::mem::size_of::<String>() as u64),
        )
        .saturating_add(
            report
                .resources
                .missing_texture_paths
                .iter()
                .fold(0u64, |bytes, path| {
                    bytes.saturating_add(path.capacity() as u64)
                }),
        )
}

pub(super) fn cache_insert(
    cache: &mut Vec<CachedScene>,
    entry: &CachedScene,
    context: &ServeContext,
) {
    let cache_limit = context.cache_limit;
    if cache_limit == 0 {
        return;
    }

    let mut entry = entry.clone();
    entry.fixed_bytes = fixed_cache_bytes(&entry);
    if let Some(index) = cache_index(cache, &entry.hash, entry.content) {
        cache.remove(index);
    }
    cache.insert(0, entry);
    cache.truncate(cache_limit);
}

// Rendering can add mipmaps even on a cache hit. Keep the most recent
// scene as before, then keep the longest prefix that fits after drawing.
pub(super) fn trim_cache(cache: &mut Vec<CachedScene>, limit: u64) {
    let mut total = 0_u64;
    for (i, entry) in cache.iter().enumerate() {
        let textures = entry
            .full_mesh
            .as_ref()
            .map_or(0, |m| m.textures.bytes())
            .saturating_add(entry.stream.as_ref().map_or(0, |s| s.textures.bytes()));
        total = total
            .saturating_add(entry.fixed_bytes)
            .saturating_add(textures);
        if total > limit {
            cache.truncate(i.max(1));
            break;
        }
    }
}

pub(super) fn cache_budget(requested: u64, capacity: &Capacity) -> u64 {
    if requested > 0 {
        requested
    } else if capacity.memory_available_bytes > 0 {
        capacity.memory_available_bytes / 2
    } else {
        u64::MAX
    }
}

fn get_cached(
    cache: &mut [CachedScene],
    hash: &str,
    content: EntityContentOptions,
) -> Option<CachedScene> {
    let index = cache_index(cache, hash, content)?;
    cache[..=index].rotate_right(1);
    Some(cache[0].clone())
}

fn cache_index(cache: &[CachedScene], hash: &str, content: EntityContentOptions) -> Option<usize> {
    cache
        .iter()
        .position(|entry| entry.hash.eq_ignore_ascii_case(hash) && entry.content == content)
}
