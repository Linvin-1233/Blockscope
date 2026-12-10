use super::image::RgbaImage;
use super::*;
use serde_json::json;

fn corpus() -> Value {
    json!({"schemaVersion": 1, "cases": [{
        "id": "magma-cubes", "file": "岩浆怪.litematic", "jar": "26.2.jar",
        "dataVersion": 4790, "entities": 3, "blockEntities": 0
    }]})
}

#[test]
fn validates_explicit_corpus_and_rejects_empty_or_unsafe_cases() {
    assert!(parse_corpus(&corpus().to_string()).is_ok());
    for (field, value) in [
        ("id", "../escape"),
        ("file", "../escape.litematic"),
        ("file", "C:\\private.litematic"),
        ("jar", "/client.jar"),
        ("jar", "..\\client.jar"),
    ] {
        let mut input = corpus();
        input["cases"][0][field] = json!(value);
        assert!(
            parse_corpus(&input.to_string()).is_err(),
            "{field}: {value}"
        );
    }
    assert!(parse_corpus(r#"{"schemaVersion":1,"cases":[]}"#).is_err());
    let mut duplicate = corpus();
    let case = duplicate["cases"][0].clone();
    duplicate["cases"].as_array_mut().unwrap().push(case);
    assert!(parse_corpus(&duplicate.to_string()).is_err());
    let mut typo = corpus();
    typo["cases"][0]["entites"] = json!(3);
    assert!(parse_corpus(&typo.to_string()).is_err());
}

#[test]
fn checked_in_corpus_has_all_five_cases_and_version_matched_jars() {
    let cases = parse_corpus(include_str!("../../data/entity_visual_cases.json")).unwrap();
    assert_eq!(cases.cases.len(), 5);
    assert_eq!(
        cases.cases.iter().map(|case| case.entities).sum::<u64>(),
        196_276
    );
    for case in cases.cases {
        assert_eq!(case.jar.starts_with("26.2"), case.data_version == 4790);
    }
}

#[test]
fn rgba_comparison_detects_color_alpha_and_size_changes() {
    let first = RgbaImage {
        width: 2,
        height: 1,
        pixels: vec![10, 20, 30, 255, 0, 0, 0, 0],
    };
    let same = compare_pixels(&first, &first).unwrap();
    assert_eq!(same.changed_pixels, 0);
    let changed = RgbaImage {
        width: 2,
        height: 1,
        pixels: vec![11, 20, 30, 255, 0, 0, 0, 1],
    };
    let diff = compare_pixels(&first, &changed).unwrap();
    assert_eq!(diff.changed_pixels, 2);
    assert_eq!(diff.alpha_changes, 1);
    let resized = RgbaImage {
        width: 1,
        height: 2,
        pixels: first.pixels.clone(),
    };
    assert!(compare_pixels(&first, &resized).is_err());
}

#[test]
fn baseline_context_rejects_changed_inputs_assets_and_camera() {
    let context = json!({"inputHash":"a", "jarHash":"b", "settings":{"size":512}});
    assert!(check_context(&context, &context).is_ok());
    for field in ["inputHash", "jarHash", "settings"] {
        let mut changed = context.clone();
        changed[field] = json!("changed");
        assert!(check_context(&context, &changed).is_err());
    }
    assert!(check_context(&context, &Value::Null).is_err());
}

#[test]
fn missing_png_is_an_error_and_rgba_round_trips() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("view.png");
    assert!(read_png(&path).is_err());
    let image = RgbaImage {
        width: 1,
        height: 1,
        pixels: vec![32, 64, 128, 255],
    };
    write_png(&path, &image).unwrap();
    assert_eq!(read_png(&path).unwrap().pixels, image.pixels);
}

#[test]
fn report_escapes_private_labels() {
    assert_eq!(escape("<script>\"'&"), "&lt;script&gt;&quot;&#39;&amp;");
}

#[test]
fn fixture_contract_rejects_wrong_versions_and_counts() {
    let case = parse_corpus(&corpus().to_string()).unwrap().cases.remove(0);
    let correct = json!({"metadata":{"minecraftDataVersion":4790},
        "statistics":{"entities":3,"blockEntities":0}});
    assert!(validate_inspect(&case, &correct).is_ok());
    for (group, field, value) in [
        ("metadata", "minecraftDataVersion", 3465),
        ("statistics", "entities", 2),
        ("statistics", "blockEntities", 1),
    ] {
        let mut wrong = correct.clone();
        wrong[group][field] = json!(value);
        assert!(validate_inspect(&case, &wrong).is_err());
    }
    assert!(validate_inspect(&case, &json!({})).is_err());
}

#[test]
fn missing_partial_or_failed_baselines_cannot_pass() {
    let corpus = parse_corpus(&corpus().to_string()).unwrap();
    let correct = json!({"schemaVersion":1,"cases":[{"id":"magma-cubes",
        "views":YAWS.iter().map(|yaw| json!({"yaw":yaw})).collect::<Vec<_>>()}]});
    assert!(validate_baseline(&correct, &corpus).is_ok());
    for bad in [
        json!({}),
        json!({"schemaVersion":1,"cases":[]}),
        json!({"schemaVersion":1,"cases":[{"id":"magma-cubes","views":[]}]}),
        json!({"schemaVersion":1,"cases":[{"id":"magma-cubes","error":"failed"}]}),
    ] {
        assert!(validate_baseline(&bad, &corpus).is_err());
    }
}

#[test]
fn baseline_with_duplicate_camera_evidence_is_rejected() {
    let corpus = parse_corpus(&corpus().to_string()).unwrap();
    let baseline = json!({"schemaVersion":1,"cases":[{"id":"magma-cubes",
        "views":(0..5).map(|_| json!({"yaw":0})).collect::<Vec<_>>()}]});
    assert!(validate_baseline(&baseline, &corpus).is_err());
}
