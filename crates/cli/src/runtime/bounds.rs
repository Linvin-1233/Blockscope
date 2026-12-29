use crate::CliError;
use blockscope_material::MaterialSnapshot;
use blockscope_mesh::{ColorBlockCatalog, MeshBuildOptions, MeshLimits, block_render_bounds};
use blockscope_scene::{Bounds, Scene};

fn stream_render_bounds(
    scene: &Scene,
    snapshot: Option<&MaterialSnapshot>,
    limits: &MeshLimits,
    options: MeshBuildOptions,
) -> Result<Bounds, CliError> {
    match snapshot {
        Some(catalog) => block_render_bounds(scene, catalog, limits, options),
        None => {
            let catalog = ColorBlockCatalog::new().map_err(CliError::internal)?;
            block_render_bounds(scene, &catalog, limits, options)
        }
    }
    .map_err(CliError::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use blockscope_material::{AssetSource, MaterialSet};
    use blockscope_mesh::{BlockCatalog, build_mesh_with_options};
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
