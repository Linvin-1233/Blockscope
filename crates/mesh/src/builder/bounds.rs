use crate::{
    BlockCatalog, MeshBuildOptions, MeshError, MeshLimits, PageMesher, PositionPacking, Quad,
    SceneBlockView, SurfaceCatalog, Vertex, region_palette_id,
};
use blockscope_scene::{Bounds, Scene};
use std::collections::BTreeSet;

type ModelBounds = [[f32; 3]; 2];

/// Measure emitted block geometry, including greedy packing at overhanging cells.
pub fn block_render_bounds<C: BlockCatalog>(
    scene: &Scene,
    catalog: &C,
    limits: &MeshLimits,
    options: MeshBuildOptions,
) -> Result<Bounds, MeshError> {
    options.validate()?;
    // Validate every region before lazily building the scene index: its
    // constructor performs coordinate arithmetic for later regions as well.
    for region in &scene.regions {
        if region.size.contains(&0) {
            continue;
        }
        for axis in 0..3 {
            page_origin(region.origin[axis])?;
            let last = region.origin[axis]
                .checked_add(i64::from(region.size[axis]) - 1)
                .ok_or_else(|| MeshError::coordinate("region bound overflow"))?;
            page_origin(last)?;
        }
    }

    let mut greedy_pages = BTreeSet::new();
    let mut surfaces = None;
    let mut float_positions = Vec::new();
    let mut float_normals = Vec::new();
    let mut bounds = scene.bounds;
    for region in &scene.regions {
        if region.size.contains(&0) {
            continue;
        }
        let models: Vec<Option<ModelBounds>> = region
            .used_palette()
            .map(|(_, state)| {
                let block = catalog.resolve(state);
                let mut bounds = [[f32::INFINITY; 3], [f32::NEG_INFINITY; 3]];
                for quad in &block.model.quads {
                    for vertex in quad.vertices {
                        for axis in 0..3 {
                            let value = vertex[axis] / 16.0;
                            bounds[0][axis] = bounds[0][axis].min(value);
                            bounds[1][axis] = bounds[1][axis].max(value);
                        }
                    }
                }
                (0..3)
                    .any(|axis| bounds[0][axis] < 0.0 || bounds[1][axis] > 1.0)
                    .then_some(bounds)
            })
            .collect();
        if models.iter().all(Option::is_none) {
            continue;
        }
        let size_x = u64::from(region.size[0]);
        let size_z = u64::from(region.size[2]);
        for (index, id) in (0..region.volume()).zip(region.states.iter()) {
            let Some(Some(model)) = usize::try_from(id)
                .ok()
                .and_then(|id| region.used_palette_index(id))
                .and_then(|index| models.get(index))
            else {
                continue;
            };
            let offsets = [
                index % size_x,
                index / size_x / size_z,
                index / size_x % size_z,
            ];
            let mut origin = [0; 3];
            let mut local = [0; 3];
            let mut extends = false;
            for axis in 0..3 {
                let offset = i64::try_from(offsets[axis])
                    .map_err(|_| MeshError::coordinate("region offset does not fit in i64"))?;
                let world = region.origin[axis]
                    .checked_add(offset)
                    .ok_or_else(|| MeshError::coordinate("world coordinate overflow"))?;
                origin[axis] = page_origin(world)?;
                // Match emit_cell's page-relative f32 addition, not a world-space
                // f64 approximation: tiny overhangs can disappear in this addition.
                local[axis] =
                    i32::try_from(world.rem_euclid(16)).expect("page-local coordinates fit in i32");
                let low = f64::from(origin[axis]) + f64::from(local[axis] as f32 + model[0][axis]);
                let high = f64::from(origin[axis]) + f64::from(local[axis] as f32 + model[1][axis]);
                extends |= low < scene.bounds.min[axis] as f64
                    || high > scene.bounds.max_exclusive[axis] as f64;
            }
            if !extends
                || catalog.suppress_model_at(std::array::from_fn(|axis| {
                    i64::from(origin[axis]) + i64::from(local[axis])
                }))
            {
                continue;
            }
            // Greedy merging can snap near-integer tangents while combining
            // faces. Only the complete page reproduces that normalization.
            if options.greedy {
                if !greedy_pages.contains(&origin) {
                    if greedy_pages.len() >= limits.max_pages {
                        return Err(MeshError::page_limit(format!(
                            "mesh exceeds {} pages",
                            limits.max_pages
                        )));
                    }
                    greedy_pages.insert(origin);
                }
                continue;
            }

            if surfaces.is_none() {
                let view = SceneBlockView::new(scene, limits)?;
                let catalog = SurfaceCatalog::new(scene, catalog);
                let scratch = catalog.scratch()?;
                surfaces = Some((view, catalog, scratch));
            }
            let (view, catalog, scratch) = surfaces.as_mut().expect("surfaces initialized");

            // SurfaceScratch only needs a 3x3x3 neighborhood. Keep its input
            // page-local so its i32 neighbor arithmetic remains safe even at
            // the extreme supported world coordinates. These catalogs do not
            // suppress position-dependent supplemental models.
            for (quad, positions, normal) in scratch.faces(catalog, local, |query| {
                let world =
                    std::array::from_fn(|axis| i64::from(origin[axis]) + i64::from(query[axis]));
                let resolved = view.resolve(world)?;
                let palette = region_palette_id(&scene.regions[resolved.region_index], world)?;
                Some([u32::try_from(resolved.region_index).ok()?, palette])
            }) {
                if options.quantize_positions {
                    float_positions.clear();
                    float_normals.clear();
                    let packed = Quad::new_with_packing(
                        std::array::from_fn(|index| Vertex {
                            position: positions[index],
                            uv: quad.uvs[index],
                        }),
                        normal,
                        quad.color,
                        quad.ao,
                        quad.texture,
                        quad.layer,
                        quad.shade,
                        &mut float_positions,
                        &mut float_normals,
                        PositionPacking::Quantize,
                    );
                    union_vertices(&mut bounds, origin, packed.positions_with(&float_positions))?;
                } else {
                    union_vertices(&mut bounds, origin, positions)?;
                }
            }
        }
    }
    if !greedy_pages.is_empty() {
        let mut mesher = PageMesher::new(scene, catalog, limits, options)?;
        for origin in greedy_pages {
            let page = mesher.build_page_with_mode(
                origin,
                super::PageMode::Stream(super::stream::STREAM_WORK_QUADS),
            )?;
            for quad in &page.quads {
                union_vertices(&mut bounds, origin, quad.positions(&page))?;
            }
        }
    }
    Ok(bounds)
}

fn union_vertices(
    bounds: &mut Bounds,
    origin: [i32; 3],
    positions: [[f32; 3]; 4],
) -> Result<(), MeshError> {
    for vertex in positions {
        for axis in 0..3 {
            let value = f64::from(origin[axis]) + f64::from(vertex[axis]);
            bounds.min[axis] = bounds.min[axis].min(integer_bound(value.floor())?);
            bounds.max_exclusive[axis] =
                bounds.max_exclusive[axis].max(integer_bound(value.ceil())?);
        }
    }
    Ok(())
}

fn page_origin(world: i64) -> Result<i32, MeshError> {
    let coord = world.div_euclid(16);
    i32::try_from(coord).map_err(|_| {
        MeshError::coordinate(format!(
            "world coordinate {world} does not fit in i32 page space"
        ))
    })?;
    let origin = coord
        .checked_mul(16)
        .ok_or_else(|| MeshError::coordinate("page origin overflow"))?;
    i32::try_from(origin)
        .map_err(|_| MeshError::coordinate(format!("page origin {origin} does not fit in i32")))
}

fn integer_bound(value: f64) -> Result<i64, MeshError> {
    if !value.is_finite() || value < i64::MIN as f64 || value >= -(i64::MIN as f64) {
        return Err(MeshError::coordinate("model bound does not fit in i64"));
    }
    Ok(value as i64)
}
