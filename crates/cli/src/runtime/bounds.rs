use crate::CliError;
use blockscope_material::MaterialSnapshot;
use blockscope_mesh::{
    BlockCatalog, ColorBlockCatalog, MeshBuildOptions, MeshError, MeshLimits, PageMesher,
    PositionPacking, Quad, SceneBlockView, SurfaceCatalog, Vertex, region_palette_id,
};
use blockscope_scene::{Bounds, Scene};
use std::collections::BTreeSet;

/// Resolve framing by emitting only cells whose models can extend the scene bounds.
pub(crate) fn stream_render_bounds(
    scene: &Scene,
    snapshot: Option<&MaterialSnapshot>,
    limits: &MeshLimits,
    options: MeshBuildOptions,
) -> Result<Bounds, CliError> {
    match snapshot {
        Some(catalog) => render_bounds(scene, catalog, limits, options),
        None => {
            let catalog = ColorBlockCatalog::new().map_err(CliError::internal)?;
            render_bounds(scene, &catalog, limits, options)
        }
    }
}

type ModelBounds = [[f32; 3]; 2];

fn render_bounds<C: BlockCatalog>(
    scene: &Scene,
    catalog: &C,
    limits: &MeshLimits,
    options: MeshBuildOptions,
) -> Result<Bounds, CliError> {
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
            if !extends {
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
                        ))
                        .into());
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
            let page = mesher.build_page(origin)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use blockscope_material::{AssetSource, MaterialSet};
    use blockscope_mesh::build_mesh_with_options;
    use blockscope_scene::{BlockStateKey, PackedIndices, Region, SceneMetadata};

    fn region(origin: [i64; 3], size: [u32; 3], names: &[&str], ids: &[u32]) -> Region {
        Region {
            name: "bounds".into(),
            origin,
            size,
            data_version: 0,
            palette: names
                .iter()
                .map(|name| BlockStateKey::simple(*name))
                .collect(),
            states: PackedIndices::from_values(PackedIndices::bits_for_palette(names.len()), ids)
                .unwrap(),
            block_entities: vec![],
            entities: vec![],
            pending_block_tick_count: 0,
            pending_fluid_tick_count: 0,
        }
    }

    fn scene(regions: Vec<Region>) -> Scene {
        Scene::new(SceneMetadata::default(), regions, vec![]).unwrap()
    }

    fn full_bounds<C: BlockCatalog>(
        scene: &Scene,
        catalog: &C,
        options: MeshBuildOptions,
    ) -> Bounds {
        let mesh =
            build_mesh_with_options(scene, catalog, &MeshLimits::default(), options).unwrap();
        let mut bounds = scene.bounds;
        for page in &mesh.pages {
            for quad in &page.quads {
                for vertex in quad.positions(page) {
                    for (axis, coordinate) in vertex.into_iter().enumerate() {
                        let value = f64::from(page.origin[axis]) + f64::from(coordinate);
                        bounds.min[axis] = bounds.min[axis].min(value.floor() as i64);
                        bounds.max_exclusive[axis] =
                            bounds.max_exclusive[axis].max(value.ceil() as i64);
                    }
                }
            }
        }
        bounds
    }

    #[test]
    fn native_signs_and_banners_match_full_geometry() {
        let catalog = ColorBlockCatalog::new().unwrap();
        for name in [
            "minecraft:oak_sign",
            "minecraft:oak_wall_hanging_sign",
            "minecraft:white_banner",
        ] {
            let scene = scene(vec![region([-1, -16, 15], [1; 3], &[name], &[0])]);
            for options in [
                MeshBuildOptions::default(),
                MeshBuildOptions::GREEDY,
                MeshBuildOptions {
                    quantize_positions: true,
                    ..Default::default()
                },
            ] {
                assert_eq!(
                    stream_render_bounds(&scene, None, &MeshLimits::default(), options).unwrap(),
                    full_bounds(&scene, &catalog, options),
                    "{name}: {options:?}"
                );
            }
        }
    }

    #[test]
    fn unused_overhang_palette_does_not_expand_bounds_or_require_pages() {
        let scene = scene(vec![region(
            [0; 3],
            [1; 3],
            &["minecraft:stone", "minecraft:oak_wall_hanging_sign"],
            &[0],
        )]);
        let catalog = ColorBlockCatalog::new().unwrap();
        assert_eq!(
            full_bounds(&scene, &catalog, MeshBuildOptions::default()),
            scene.bounds
        );
        let limits = MeshLimits {
            max_pages: 0,
            ..Default::default()
        };
        assert_eq!(
            stream_render_bounds(&scene, None, &limits, MeshBuildOptions::default()).unwrap(),
            scene.bounds
        );
    }

    fn pack_snapshot() -> MaterialSnapshot {
        let root = tempfile::tempdir().unwrap();
        let assets = root.path().join("assets/minecraft");
        std::fs::create_dir_all(assets.join("blockstates")).unwrap();
        std::fs::create_dir_all(assets.join("models/block")).unwrap();
        for (name, culled) in [("bounds_overhang", false), ("bounds_culled", true)] {
            let blockstate = serde_json::json!({
                "variants": {"": {"model": format!("minecraft:block/{name}")}}
            });
            let mut face = serde_json::json!({"texture": "minecraft:block/bounds_missing"});
            if culled {
                face["cullface"] = serde_json::json!("east");
            }
            let model = serde_json::json!({
                "elements": [{
                    "from": [-0.0032, -8, 0],
                    "to": [16.0032, 24, 16],
                    "faces": {"west": face}
                }]
            });
            std::fs::write(
                assets.join(format!("blockstates/{name}.json")),
                serde_json::to_vec(&blockstate).unwrap(),
            )
            .unwrap();
            std::fs::write(
                assets.join(format!("models/block/{name}.json")),
                serde_json::to_vec(&model).unwrap(),
            )
            .unwrap();
        }
        std::fs::write(
            assets.join("blockstates/bounds_epsilon.json"),
            serde_json::to_vec(&serde_json::json!({
                "variants": {"": {"model": "minecraft:block/bounds_epsilon"}}
            }))
            .unwrap(),
        )
        .unwrap();
        std::fs::write(
            assets.join("models/block/bounds_epsilon.json"),
            serde_json::to_vec(&serde_json::json!({
                "ambientocclusion": false,
                "elements": [{
                    "from": [-0.0008, 0, 0],
                    "to": [15.9992, 16, 16],
                    "faces": {"north": {"texture": "minecraft:block/bounds_missing"}}
                }]
            }))
            .unwrap(),
        )
        .unwrap();
        let mut source = AssetSource::new();
        source.add_dir(root.path()).unwrap();
        let materials = MaterialSet::open(source).unwrap();
        materials.snapshot(
            [
                "minecraft:bounds_overhang",
                "minecraft:bounds_culled",
                "minecraft:bounds_epsilon",
                "minecraft:stone",
            ]
            .into_iter()
            .map(BlockStateKey::simple),
        )
    }

    #[test]
    fn resolved_pack_overhangs_match_packing_at_negative_page_edges() {
        let snapshot = pack_snapshot();
        for x in [
            i64::from(i32::MIN),
            -17,
            -16,
            -1,
            0,
            15,
            16,
            i64::from(i32::MAX),
        ] {
            let scene = scene(vec![region(
                [x, -1, 16],
                [1; 3],
                &["minecraft:bounds_overhang"],
                &[0],
            )]);
            for options in [
                MeshBuildOptions::default(),
                MeshBuildOptions::GREEDY,
                MeshBuildOptions {
                    quantize_positions: true,
                    greedy: true,
                    ..Default::default()
                },
            ] {
                let expected = full_bounds(&scene, &snapshot, options);
                assert!(expected.min[1] < scene.bounds.min[1]);
                assert_eq!(
                    stream_render_bounds(&scene, Some(&snapshot), &MeshLimits::default(), options)
                        .unwrap(),
                    expected
                );
            }
        }
    }

    #[test]
    fn greedy_tangent_snapping_matches_full_mesh_bounds() {
        let snapshot = pack_snapshot();
        let scene = scene(vec![region(
            [0; 3],
            [2, 1, 1],
            &["minecraft:bounds_epsilon"],
            &[0, 0],
        )]);
        let exact = full_bounds(&scene, &snapshot, MeshBuildOptions::default());
        let greedy = full_bounds(&scene, &snapshot, MeshBuildOptions::GREEDY);
        assert_eq!(exact.min[0], -1);
        assert_eq!(greedy, scene.bounds);
        for options in [MeshBuildOptions::default(), MeshBuildOptions::GREEDY] {
            assert_eq!(
                stream_render_bounds(&scene, Some(&snapshot), &MeshLimits::default(), options)
                    .unwrap(),
                full_bounds(&scene, &snapshot, options),
            );
        }
    }

    #[test]
    fn interior_overhang_does_not_require_a_page_index() {
        let snapshot = pack_snapshot();
        let mut ids = vec![1; 27];
        ids[13] = 0;
        let scene = scene(vec![region(
            [-1; 3],
            [3; 3],
            &["minecraft:bounds_overhang", "minecraft:stone"],
            &ids,
        )]);
        let options = MeshBuildOptions::default();
        assert_eq!(full_bounds(&scene, &snapshot, options), scene.bounds);
        let limits = MeshLimits {
            max_pages: 0,
            ..Default::default()
        };
        assert_eq!(
            stream_render_bounds(&scene, Some(&snapshot), &limits, options).unwrap(),
            scene.bounds
        );
    }

    #[test]
    fn later_air_masks_resolved_overhangs() {
        let snapshot = pack_snapshot();
        let scene = scene(vec![
            region([-16, 0, 0], [1; 3], &["minecraft:bounds_overhang"], &[0]),
            region([-16, 0, 0], [1; 3], &["minecraft:air"], &[0]),
        ]);
        let options = MeshBuildOptions::default();
        assert_eq!(full_bounds(&scene, &snapshot, options), scene.bounds);
        assert_eq!(
            stream_render_bounds(&scene, Some(&snapshot), &MeshLimits::default(), options).unwrap(),
            scene.bounds
        );
    }

    #[test]
    fn cullface_removes_overhang_before_bounds_union() {
        let snapshot = pack_snapshot();
        let scene = scene(vec![region(
            [-1, 0, 0],
            [2, 1, 1],
            &["minecraft:bounds_culled", "minecraft:stone"],
            &[0, 1],
        )]);
        for options in [MeshBuildOptions::default(), MeshBuildOptions::GREEDY] {
            assert_eq!(full_bounds(&scene, &snapshot, options), scene.bounds);
            assert_eq!(
                stream_render_bounds(&scene, Some(&snapshot), &MeshLimits::default(), options)
                    .unwrap(),
                scene.bounds
            );
        }
    }
}
