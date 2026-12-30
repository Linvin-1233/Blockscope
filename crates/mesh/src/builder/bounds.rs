use crate::{
    BlockCatalog, MeshBuildOptions, MeshError, MeshLimits, PageMesher, PositionPacking, Quad,
    SceneBlockView, SurfaceCatalog, Vertex, region_palette_id,
};
use blockscope_scene::{Bounds, Scene};
use std::collections::BTreeSet;

type ModelBounds = [[f32; 3]; 2];

// Bound the overhang after the same page-local f32 addition used by emit_cell.
// A cell farther from every region edge cannot extend the scene bounds.
fn boundary_cells(
    models: &[Option<ModelBounds>],
    size: [u32; 3],
    volume: u64,
) -> impl Iterator<Item = u64> {
    let mut extent = [[0.0_f32; 3], [1.0; 3]];
    for model in models.iter().flatten() {
        for axis in 0..3 {
            extent[0][axis] = extent[0][axis].min(model[0][axis]);
            extent[1][axis] = extent[1][axis].max(model[1][axis]);
        }
    }
    let [x, y, z] = std::array::from_fn(|axis| {
        let mut low = 0;
        let mut high = 0;
        for local in 0..16 {
            let offset = local as f32;
            low = low.max((f64::from(offset) - f64::from(offset + extent[0][axis])).ceil() as u64);
            high = high
                .max((f64::from(offset + extent[1][axis]) - f64::from(offset) - 1.).ceil() as u64);
        }
        low..u64::from(size[axis]).saturating_sub(high)
    });
    let [width, height, depth] = size.map(u64::from);
    let regular = width.checked_mul(depth).and_then(|n| n.checked_mul(height)) == Some(volume);
    (0..volume.div_ceil(width)).flat_map(move |row| {
        let start = row * width;
        let end = start.saturating_add(width).min(volume);
        if regular && !x.is_empty() && y.contains(&(row / depth)) && z.contains(&(row % depth)) {
            (start..start + x.start).chain(start + x.end..end)
        } else {
            (start..end).chain(end..end)
        }
    })
}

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
        for index in boundary_cells(&models, region.size, region.volume()) {
            let id = region.states.get(index);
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
            // For a single exact region the model encloses every emitted
            // face. Once a previous face has extended the integer bounds,
            // another overhang within them needs no neighborhood replay.
            let covered =
                if scene.regions.len() == 1 && !options.greedy && !options.quantize_positions {
                    &bounds
                } else {
                    &scene.bounds
                };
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
                extends |=
                    low < covered.min[axis] as f64 || high > covered.max_exclusive[axis] as f64;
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

            // Pack page-relative positions while looking up neighbors and
            // model replacements in world space, even at the i32 endpoints.
            for (quad, positions, normal) in
                scratch.faces_in_page(catalog, origin, local, |query| {
                    let world = std::array::from_fn(|axis| {
                        i64::from(origin[axis]) + i64::from(query[axis])
                    });
                    let resolved = view.resolve(world)?;
                    let palette = region_palette_id(&scene.regions[resolved.region_index], world)?;
                    Some([u32::try_from(resolved.region_index).ok()?, palette])
                })
            {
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
