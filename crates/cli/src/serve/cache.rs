use super::*;

pub(super) fn estimated_cache_bytes(
    scene: &Scene,
    mesh: &Mesh,
    textures: Option<&TextureSet>,
    report: &blockscope_entity_mesh::SceneRenderReport,
) -> u64 {
    let texture_bytes = textures.map(TextureSet::bytes).unwrap_or(0);
    let diagnostics_bytes = report.diagnostics.iter().fold(0u64, |bytes, diagnostic| {
        bytes
            .saturating_add(diagnostic.region.capacity() as u64)
            .saturating_add(diagnostic.entity_id.capacity() as u64)
            .saturating_add(diagnostic.message.capacity() as u64)
            .saturating_add(diagnostic.variant_id.as_ref().map_or(0, |id| id.capacity()) as u64)
    });
    let report_bytes =
        (std::mem::size_of_val(report) as u64)
            .saturating_add((report.diagnostics.capacity() as u64).saturating_mul(
                std::mem::size_of::<blockscope_entity_mesh::EntityMeshDiagnostic>() as u64,
            ))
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
            );
    scene
        .heap_bytes()
        .saturating_add(mesh.heap_bytes())
        .saturating_add(texture_bytes)
        .saturating_add(report_bytes)
        .saturating_add(std::mem::size_of::<CachedScene>() as u64)
}

pub(super) fn cache_insert(
    cache: &mut Vec<CachedScene>,
    entry: CachedScene,
    cache_limit: usize,
    cache_bytes: u64,
) {
    if cache_limit == 0 {
        return;
    }

    let mut total = cache.iter().map(|entry| entry.bytes).sum::<u64>();
    while !cache.is_empty() {
        let count_over = cache.len() + 1 > cache_limit;
        let bytes_over = cache_bytes != u64::MAX && total.saturating_add(entry.bytes) > cache_bytes;
        if !count_over && !bytes_over {
            break;
        }
        if let Some(removed) = cache.pop() {
            total = total.saturating_sub(removed.bytes);
        }
    }

    cache.insert(0, entry);
    cache.truncate(cache_limit);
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

pub(super) fn take_cached(
    cache: &mut Vec<CachedScene>,
    hash: &str,
    content: blockscope_entity_mesh::EntityContentOptions,
) -> Option<CachedScene> {
    let index = cache.iter().position(|entry| {
        entry.hash.eq_ignore_ascii_case(hash)
            && entry.content.include_entities == content.include_entities
            && entry.content.include_block_entity_details == content.include_block_entity_details
    })?;
    Some(cache.remove(index))
}
