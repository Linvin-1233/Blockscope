use super::*;
use crate::query::ResponseFormat;
use blockscope_entity_mesh::{ScenePreparationOptions, prepare_scene_mesh};

fn double_list(name: &str, values: &[f64]) -> Vec<u8> {
    let mut payload = vec![6];
    payload.extend_from_slice(&(values.len() as i32).to_be_bytes());
    for value in values {
        payload.extend_from_slice(&value.to_be_bytes());
    }
    named(9, name, &payload)
}

fn entity(id: &str, x: f64) -> Vec<u8> {
    let mut data = string("id", id);
    data.extend(double_list("Pos", &[x, 0.0, 0.5]));
    compound_payload(&data)
}

fn sign() -> Vec<u8> {
    let mut data = string("id", "minecraft:sign");
    for axis in ["x", "y", "z"] {
        data.extend(int(axis, 0));
    }
    data.extend(string("Text1", r#"{"text":"A"}"#));
    data.extend(string("Color", "red"));
    data.extend(named(1, "GlowingText", &[1]));
    data.extend(string("PrivateSecret", "do-not-expose-retained-nbt"));
    compound_payload(&data)
}

fn fixture(state: &str, entities: &[Vec<u8>], details: &[Vec<u8>]) -> Vec<u8> {
    let mut region = vec3i("Position", 0, 0, 0);
    region.extend(vec3i("Size", 1, 1, 1));
    region.extend(list_of_compounds(
        "BlockStatePalette",
        &[palette_entry(state)],
    ));
    region.extend(long_array("BlockStates", &[0]));
    region.extend(list_of_compounds("Entities", entities));
    region.extend(list_of_compounds("TileEntities", details));
    let mut data = int("Version", 7);
    data.extend(int("MinecraftDataVersion", 3700));
    data.extend(compound("Metadata", &string("Name", "worker-entities")));
    data.extend(compound("Regions", &compound("main", &region)));
    root(&data)
}

fn solid_png(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&color.repeat((width * height) as usize))
            .unwrap();
        writer.finish().unwrap();
    }
    bytes
}

fn entity_pack() -> Vec<u8> {
    entity_pack_with_pig_size(64)
}

fn entity_pack_with_pig_size(size: u32) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (path, data) in [
        ("assets/minecraft/textures/entity/pig/pig.png", solid_png(size, size, [20, 230, 20, 255])),
        ("assets/minecraft/textures/entity/pig/temperate_pig.png", solid_png(size, size, [20, 230, 20, 255])),
        ("assets/minecraft/textures/entity/signs/oak.png", solid_png(64, 32, [140, 100, 50, 255])),
        ("assets/minecraft/textures/font/test.png", solid_png(8, 8, [255, 255, 255, 255])),
        ("assets/minecraft/font/default.json", br#"{"providers":[{"type":"bitmap","file":"minecraft:font/test.png","ascent":7,"height":8,"chars":["A"]}]}"#.to_vec()),
        ("assets/minecraft/blockstates/cached_heavy.json", br#"{"variants":{"":{"model":"minecraft:block/cached_heavy"}}}"#.to_vec()),
        ("assets/minecraft/models/block/cached_heavy.json", br##"{"textures":{"all":"entity/pig/pig"},"elements":[{"from":[0,0,0],"to":[16,16,16],"faces":{"up":{"texture":"#all"}}}]}"##.to_vec()),
    ] {
        writer.start_file(path, options).unwrap();
        writer.write_all(&data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn pixels(bytes: &[u8]) -> Vec<u8> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes)).read_info().unwrap();
    let mut pixels = vec![0; decoder.output_buffer_size().unwrap()];
    let info = decoder.next_frame(&mut pixels).unwrap();
    pixels.truncate(info.buffer_size());
    pixels
}

fn report(
    input: &[u8],
    mut query: QueryOptions,
    materials: Option<&MaterialSet>,
) -> serde_json::Value {
    query.format = Some(ResponseFormat::Report);
    match render_response(prepare_render(input, &query).unwrap(), materials).unwrap() {
        RenderResponse::Report(bytes) => serde_json::from_slice(&bytes).unwrap(),
        RenderResponse::Png(_) => panic!("expected a report, not PNG bytes"),
    }
}

#[test]
fn entity_only_outside_block_bounds_is_visible_and_reported_without_pack() {
    let input = fixture("minecraft:air", &[entity("minecraft:pig", 20.5)], &[]);
    let parsed = prepare_render(&input, &query()).unwrap();
    assert_eq!(parsed.scene.bounds.max_exclusive[0], 1);
    let image = render_png(parsed, None).unwrap();
    assert!(
        pixels(&image)
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| pixel[3] != 0)
    );
    let report = report(&input, query(), None);
    assert_eq!(report["schemaVersion"], 1);
    assert_eq!(report["backend"], "cpu");
    assert_eq!(report["entities"]["rendered"], 1);
    assert!(report["entities"]["quads"].as_u64().unwrap() > 0);
    assert!(report["renderBounds"]["maxExclusive"][0].as_i64().unwrap() > 20);
    assert!(report["resources"].is_object());
    let disabled = QueryOptions {
        include_entities: Some(false),
        ..query()
    };
    let blank = render_png(prepare_render(&input, &disabled).unwrap(), None).unwrap();
    assert!(
        pixels(&blank)
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| pixel[3] == 0)
    );
}

#[test]
fn in_memory_pack_textures_change_actual_entity_pixels() {
    let input = fixture("minecraft:air", &[entity("minecraft:pig", 0.5)], &[]);
    let color = render_png(prepare_render(&input, &query()).unwrap(), None).unwrap();
    let materials = materials_from_pack(entity_pack()).unwrap();
    let textured = render_png(prepare_render(&input, &query()).unwrap(), Some(&materials)).unwrap();
    let rgba = pixels(&textured);
    assert_ne!(rgba, pixels(&color));
    assert!(
        rgba.as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[1] > 150 && p[0] < 60 && p[3] > 0)
    );
}

#[test]
fn warm_isolate_material_caches_do_not_exhaust_the_next_requests_texture_quota() {
    let materials = materials_from_pack(entity_pack_with_pig_size(2048)).unwrap();
    let large = fixture("minecraft:air", &[entity("minecraft:pig", 0.5)], &[]);
    // Populate the shared cache outside a request, as a long-lived isolate may do.
    let warm = materials.snapshot([blockscope_scene::BlockStateKey::simple(
        "minecraft:cached_heavy",
    )]);
    assert!(warm.textures().bytes() > crate::render::MAX_TEXTURE_BYTES);
    let blocks = fixture("minecraft:stone", &[], &[]);
    let response = report(&blocks, query(), Some(&materials));
    assert_eq!(response["entities"]["entities"], 0);
    assert_eq!(response["resources"]["text"]["fontsLoaded"], 0);
    let error = render_response(prepare_render(&large, &query()).unwrap(), Some(&materials))
        .err()
        .unwrap();
    assert_eq!((error.status, error.code.as_str()), (413, "ASSET_LIMIT"));
}

#[test]
fn oversized_entity_textures_fail_both_output_formats_without_color_fallback() {
    let input = fixture("minecraft:air", &[entity("minecraft:pig", 0.5)], &[]);
    let materials = materials_from_pack(entity_pack_with_pig_size(2048)).unwrap();
    for format in [ResponseFormat::Png, ResponseFormat::Report] {
        let mut prepared = prepare_render(&input, &query()).unwrap();
        prepared.format = format;
        let error = render_response(prepared, Some(&materials)).err().unwrap();
        assert_eq!((error.status, error.code.as_str()), (413, "ASSET_LIMIT"));
    }
}

#[test]
fn independent_switches_keep_retained_sign_text_visible_without_entities() {
    let input = fixture(
        "minecraft:oak_sign",
        &[entity("minecraft:pig", 2.5)],
        &[sign()],
    );
    let materials = materials_from_pack(entity_pack()).unwrap();
    for (entities, details) in [(true, true), (true, false), (false, true), (false, false)] {
        let query = QueryOptions {
            width: Some(128),
            height: Some(128),
            yaw: Some(0.0),
            elevation: Some(0.0),
            include_entities: Some(entities),
            include_block_entity_details: Some(details),
            ..QueryOptions::default()
        };
        let prepared = prepare_render(&input, &query).unwrap();
        assert!(
            prepared.scene.regions[0].block_entities[0]
                .data
                .get("Text1")
                .is_some()
        );
        let rgba = pixels(&render_png(prepared, Some(&materials)).unwrap());
        let has_glyph = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[0] > 200 && p[1] < 40 && p[2] < 40 && p[3] > 0);
        assert_eq!(has_glyph, details, "entities={entities}, details={details}");
        // Turning details off must not remove the sign's base geometry.
        assert!(rgba.as_chunks::<4>().0.iter().any(|p| p[3] > 0));
        let metadata = report(&input, query, Some(&materials));
        assert_eq!(metadata["content"]["includeEntities"], entities);
        assert_eq!(metadata["content"]["includeBlockEntityDetails"], details);
        assert_eq!(metadata["entities"]["rendered"], u64::from(entities));
        assert!(!metadata.to_string().contains("do-not-expose-retained-nbt"));
    }
}

#[test]
fn query_defaults_and_malformed_booleans_have_unambiguous_semantics() {
    let defaults: QueryOptions = serde_json::from_str("{}").unwrap();
    assert!(defaults.content().include_entities);
    assert!(defaults.content().include_block_entity_details);
    let query: QueryOptions = serde_json::from_str(
        r#"{"includeEntities":"false","includeBlockEntityDetails":"true","format":"report"}"#,
    )
    .unwrap();
    assert!(!query.content().include_entities);
    assert!(query.content().include_block_entity_details);
    assert_eq!(query.format, Some(ResponseFormat::Report));
    for key in ["includeEntities", "includeBlockEntityDetails"] {
        for invalid in ["", "0", "1", "TRUE", "False", "no"] {
            let raw = serde_json::json!({(key): invalid});
            assert!(serde_json::from_value::<QueryOptions>(raw).is_err());
        }
    }
    assert!(serde_json::from_str::<QueryOptions>(r#"{"format":"json"}"#).is_err());
}

#[test]
fn malformed_options_and_inputs_do_not_become_successful_reports() {
    let invalid = QueryOptions {
        width: Some(1025),
        format: Some(ResponseFormat::Report),
        ..query()
    };
    let error = prepare_render(&tiny_litematic(), &invalid).err().unwrap();
    assert_eq!(
        (error.status, error.code.as_str()),
        (400, "INVALID_REQUEST")
    );
    let invalid = QueryOptions {
        supersample: Some(3),
        ..query()
    };
    assert_eq!(
        prepare_render(&tiny_litematic(), &invalid)
            .err()
            .unwrap()
            .status,
        400
    );
    let invalid = QueryOptions {
        yaw: Some(f32::NAN),
        ..query()
    };
    assert_eq!(
        prepare_render(&tiny_litematic(), &invalid)
            .err()
            .unwrap()
            .status,
        400
    );
    let error = prepare_render(b"not nbt", &query()).err().unwrap();
    assert_eq!(error.status, 422);
    // HTTP reading rejects oversize chunks before the NBT preparation entry.
    let oversized = vec![0; MAX_INPUT_BYTES + 1];
    let mut body = Vec::new();
    assert!(!crate::append_with_limit(
        &mut body,
        &oversized,
        MAX_INPUT_BYTES
    ));
    assert!(body.is_empty(), "rejected request bytes must not be copied");
}

#[test]
fn report_preserves_missing_context_diagnostics_and_preparation_errors() {
    let input = fixture("minecraft:air", &[entity("example:unknown", 0.5)], &[]);
    let metadata = report(&input, query(), None);
    assert_eq!(metadata["entities"]["unknown"], 1);
    assert!(
        metadata["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "ENTITY_MESH_UNKNOWN_ENTITY")
    );
    for format in [ResponseFormat::Png, ResponseFormat::Report] {
        let input = fixture("minecraft:air", &[entity("minecraft:pig", 0.5)], &[]);
        let mut prepared = prepare_render(&input, &query()).unwrap();
        prepared.mesh_limits.max_quads = 1;
        prepared.format = format;
        let error = render_response(prepared, None).err().unwrap();
        assert_eq!(
            (error.status, error.code.as_str()),
            (413, "ENTITY_MESH_LIMIT")
        );

        // Block quotas are enforced during replay, after scene preparation.
        let mut prepared = prepare_render(&tiny_litematic(), &query()).unwrap();
        prepared.mesh_limits.max_quads = 1;
        prepared.format = format;
        let error = render_response(prepared, None).err().unwrap();
        assert_eq!(
            (error.status, error.code.as_str()),
            (413, "MESH_LIMIT_EXCEEDED")
        );
    }
}

#[test]
fn report_exposes_offline_profile_and_unavailable_world_context() {
    let has_diagnostic = |metadata: &serde_json::Value, code: &str, needle: &str| {
        metadata["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|diagnostic| {
                diagnostic["code"].as_str() == Some(code)
                    && diagnostic["message"]
                        .as_str()
                        .unwrap_or_default()
                        .contains(needle)
            })
    };

    // Offline player profile stays unavailable, with its profile context.
    let mut data = string("id", "minecraft:skull");
    for axis in ["x", "y", "z"] {
        data.extend(int(axis, 0));
    }
    data.extend(compound(
        "profile",
        &string("texture", "https://example.invalid/private-skin.png"),
    ));
    let input = fixture("minecraft:player_head", &[], &[compound_payload(&data)]);
    let metadata = report(&input, query(), None);
    assert!(
        has_diagnostic(
            &metadata,
            "ENTITY_MESH_UNAVAILABLE_PROFILE",
            "profile: custom skin is unavailable offline",
        ),
        "{metadata}"
    );

    let portal_input = |state: &str| {
        let mut data = string("id", state);
        for axis in ["x", "y", "z"] {
            data.extend(int(axis, 0));
        }
        fixture(state, &[], &[compound_payload(&data)])
    };

    // Without local portal assets the projected surface now reports the
    // missing texture and its path, not the former missing-context state.
    let missing_portal = report(&portal_input("minecraft:end_portal"), query(), None);
    assert!(
        has_diagnostic(
            &missing_portal,
            "ENTITY_MESH_MISSING_TEXTURE",
            "portal surface: portal material requires a valid local texture environment/end_sky.png",
        ),
        "{missing_portal}"
    );
    assert!(
        !missing_portal["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|diagnostic| diagnostic["code"] == "ENTITY_MESH_MISSING_CONTEXT"),
        "{missing_portal}"
    );
    assert!(
        missing_portal["resources"]["missingTexturePaths"]
            .as_array()
            .unwrap()
            .iter()
            .any(|path| path == "environment/end_sky"),
        "{missing_portal}"
    );

    // Without assets a gateway reports both the missing surface texture
    // and the retained beam context.
    let missing_gateway = report(&portal_input("minecraft:end_gateway"), query(), None);
    assert!(
        has_diagnostic(
            &missing_gateway,
            "ENTITY_MESH_MISSING_TEXTURE",
            "portal surface:",
        ),
        "{missing_gateway}"
    );
    assert!(
        has_diagnostic(
            &missing_gateway,
            "ENTITY_MESH_MISSING_CONTEXT",
            "gateway beam:",
        ),
        "{missing_gateway}"
    );

    // Known synthetic local textures resolve the static projected surface:
    // no missing-texture and no missing-context (shader) diagnostic. PNG
    // rendering of the effect itself is covered at the lower mesh layer.
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (path, color) in [
        (
            "assets/minecraft/textures/environment/end_sky.png",
            [1, 2, 3, 255],
        ),
        (
            "assets/minecraft/textures/entity/end_portal/end_portal.png",
            [4, 5, 6, 255],
        ),
    ] {
        writer.start_file(path, options).unwrap();
        writer.write_all(&solid_png(1, 1, color)).unwrap();
    }
    let pack = writer.finish().unwrap().into_inner();
    let materials = materials_from_pack(pack).unwrap();

    let textured_portal = report(
        &portal_input("minecraft:end_portal"),
        query(),
        Some(&materials),
    );
    assert!(
        textured_portal["diagnostics"]
            .as_array()
            .unwrap()
            .is_empty(),
        "{textured_portal}"
    );
    assert!(
        textured_portal["resources"]["missingTexturePaths"]
            .as_array()
            .unwrap()
            .is_empty(),
        "{textured_portal}"
    );

    // A gateway keeps only the beam context once its surface resolves.
    let textured_gateway = report(
        &portal_input("minecraft:end_gateway"),
        query(),
        Some(&materials),
    );
    let diagnostics = textured_gateway["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 1, "{textured_gateway}");
    assert_eq!(
        diagnostics[0]["code"].as_str(),
        Some("ENTITY_MESH_MISSING_CONTEXT"),
        "{textured_gateway}"
    );
    assert!(
        diagnostics[0]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("gateway beam:"),
        "{textured_gateway}"
    );
}

#[test]
fn worker_streamed_complete_geometry_matches_exact_in_memory_render() {
    let input = fixture(
        "minecraft:oak_sign",
        &[entity("minecraft:pig", 2.5)],
        &[sign()],
    );
    let request = prepare_render(&input, &query()).unwrap();
    let materials = materials_from_pack(entity_pack()).unwrap();
    let prepared = prepare_scene_mesh(
        &request.scene,
        Some(&materials),
        &request.mesh_limits,
        ScenePreparationOptions {
            threads: 1,
            max_texture_bytes: crate::render::MAX_TEXTURE_BYTES,
            ..ScenePreparationOptions::default()
        },
        None,
    )
    .unwrap();
    let mut options = request.options.clone();
    options.force_streaming = false;
    options.render_bounds = Some(prepared.render_bounds);
    assert!(!blockscope_render::will_stream(&prepared.mesh, &options));
    let exact = blockscope_render::render_mesh_with_textures(
        &request.scene,
        &prepared.mesh,
        &options,
        &prepared.textures,
    )
    .unwrap();
    let streamed = render_png(request, Some(&materials)).unwrap();
    assert_eq!(pixels(&streamed), exact.rgba);
}
