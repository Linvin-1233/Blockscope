#![cfg(not(feature = "gpu"))]

mod support;

use std::fs;
use std::path::Path;
use support::*;

#[test]
fn streaming_gpu_requires_a_surviving_portal_block_to_fall_back() {
    let assets = portal_assets();
    for cover in ["minecraft:stone", "minecraft:air"] {
        let portal = region_with_palette(
            "a_portal",
            [-1, 0, 0],
            [2, 1, 1],
            None,
            &[palette_entry("minecraft:end_portal")],
            &[0],
        );
        for (width, visible) in [(1, true), (2, false)] {
            let overlay = region_with_palette(
                "b_cover",
                [-1, 0, 0],
                [width, 1, 1],
                None,
                &[palette_entry(cover)],
                &[0],
            );
            let fixture = litematic(
                7,
                None,
                3700,
                &metadata("portal overlap", [2, 1, 1], 2, 2 + i64::from(width), 2),
                &[portal.clone(), overlay],
            );
            assert_backends(
                &fixture,
                assets.path(),
                visible,
                &format!("{cover}/{width}"),
            );
        }
    }
}

#[test]
fn streaming_gpu_requires_an_emitted_gateway_face_to_fall_back() {
    let assets = portal_assets();
    // Use a resource-pack stone model to exercise the mesher's face coverage.
    write_material_pack(assets.path());
    let palette = [
        palette_entry("minecraft:stone"),
        palette_entry("minecraft:end_gateway"),
        palette_entry("minecraft:air"),
    ];
    for (top, visible) in [(2, true), (0, false)] {
        let mut cells = [0; 27];
        cells[13] = 1;
        cells[22] = top;
        let states = blockscope_scene::PackedIndices::from_values(2, &cells).unwrap();
        let region = region_with_palette("gateway", [0; 3], [3; 3], None, &palette, states.longs());
        let fixture = litematic(
            7,
            None,
            3700,
            &metadata("gateway coverage", [3; 3], 1, 27, 27),
            &[region],
        );
        assert_backends(&fixture, assets.path(), visible, &format!("gateway/{top}"));
    }
}

#[test]
fn an_emitted_block_display_portal_can_require_cpu_streaming() {
    let assets = portal_assets();
    let display = compound_payload(
        &[
            string("id", "minecraft:block_display"),
            double_list("Pos", &[1.0, 0.0, 0.0]),
            float_list("Rotation", &[0.0, 0.0]),
            compound("block_state", &string("Name", "minecraft:end_portal")),
        ]
        .concat(),
    );
    let palette = [palette_entry("minecraft:stone")];
    for (entities, visible) in [(vec![display], true), (vec![], false)] {
        let region = region_with_palette_and_lists(
            "display",
            [0; 3],
            [1; 3],
            None,
            &palette,
            &[0],
            &RegionLists {
                entities,
                ..Default::default()
            },
        );
        let fixture = litematic(
            7,
            None,
            3700,
            &metadata("supplemental portal", [1; 3], 1, 1, 1),
            &[region],
        );
        assert_backends(&fixture, assets.path(), visible, "supplemental portal");
    }
}

fn portal_assets() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (path, rgba) in [
        ("environment/end_sky.png", [10, 20, 30, 255]),
        ("entity/end_portal/end_portal.png", [50, 60, 70, 255]),
    ] {
        let path = dir.path().join("assets/minecraft/textures").join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut encoder = png::Encoder::new(fs::File::create(path).unwrap(), 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&rgba).unwrap();
        writer.finish().unwrap();
    }
    dir
}

fn assert_backends(fixture: &[u8], assets: &Path, portal_visible: bool, case: &str) {
    let file = write_fixture(fixture);
    let dir = tempfile::tempdir().unwrap();
    for mode in ["off", "on"] {
        let image = dir.path().join(format!("{mode}.png"));
        let output = run(&[
            "render",
            file.path().to_str().unwrap(),
            "--resource-pack",
            assets.to_str().unwrap(),
            "--backend",
            "gpu",
            "--stream-mesh",
            mode,
            "--width",
            "64",
            "--height",
            "64",
            "--json",
            "--output",
            image.to_str().unwrap(),
        ]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        if portal_visible {
            assert!(output.status.success(), "{case}/{mode}: {stderr}");
            let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(report["backendUsed"], "cpu", "{case}/{mode}");
            assert!(image.is_file(), "{case}/{mode}");
        } else {
            assert_eq!(output.status.code(), Some(2), "{case}/{mode}: {stderr}");
            assert!(
                stderr.contains("BACKEND_UNAVAILABLE"),
                "{case}/{mode}: {stderr}"
            );
            assert!(!image.exists(), "{case}/{mode}");
        }
    }
}
