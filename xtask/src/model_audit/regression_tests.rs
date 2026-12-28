use super::*;

fn layer() -> RawLayer {
    serde_json::from_value(serde_json::json!({
        "textureWidth": 64, "textureHeight": 64,
        "parts": [{
            "name": "root", "x": 0, "y": 0, "z": 0,
            "xRot": 0, "yRot": 0, "zRot": 0,
            "children": [{
                "name": "head", "x": 0, "y": 0, "z": 0,
                "xRot": 0, "yRot": 0, "zRot": 0,
                "boxes": [{
                    "origin": [0, 0, 0], "dimensions": [8, 8, 8],
                    "grow": [0, 0, 0], "mirror": false, "u": 0, "v": 0
                }]
            }]
        }]
    }))
    .unwrap()
}

#[test]
fn rejects_non_root_scale_instead_of_silently_ignoring_it() {
    let mut dump = layer();
    dump.parts[0].children[0].x_scale = 0.5;
    assert!(normalize_layer(&dump, 0.0).is_err());
}

#[test]
fn rejects_multiple_roots_and_root_boxes() {
    let mut dump = layer();
    dump.parts.push(layer().parts.remove(0));
    assert!(normalize_layer(&dump, 0.0).is_err());
    let mut dump = layer();
    dump.parts[0].boxes = layer().parts.remove(0).children.remove(0).boxes;
    assert!(normalize_layer(&dump, 0.0).is_err());
}

#[test]
fn rejects_scaled_root_when_uv_dimensions_are_not_preserved() {
    let mut dump = layer();
    dump.parts[0].x_scale = 0.7;
    dump.parts[0].y_scale = 0.7;
    dump.parts[0].z_scale = 0.7;
    assert!(normalize_layer(&dump, 0.0).is_err());
}

#[test]
fn preserves_nonunit_uv_scale_and_rejects_nonpositive_values() {
    let mut json = serde_json::json!({
        "origin": [0, 0, 0], "dimensions": [8, 8, 8], "grow": [0, 0, 0],
        "mirror": false, "u": 0, "v": 0, "uScale": 2, "vScale": 1
    });
    let box_: RawBox = serde_json::from_value(json.take()).unwrap();
    let mut dump = layer();
    dump.parts[0].children[0].boxes = vec![box_];
    let normalized = normalize_layer(&dump, 0.0).unwrap();
    assert_eq!(normalized["head"].boxes[0].uv_scale, [2.0, 1.0]);
    for value in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        dump.parts[0].children[0].boxes[0].v_scale = value;
        assert!(normalize_layer(&dump, 0.0).is_err());
    }
}

#[test]
fn root_transform_keeps_scale_and_offset_math_explicit() {
    let mut dump = layer();
    let root = &mut dump.parts[0];
    root.x_scale = 0.9375;
    root.y_scale = 0.9375;
    root.z_scale = 0.9375;
    root.y = 1.501;
    let transform = RootTransform::from_layer(&dump).unwrap();
    assert_eq!(transform.scale, [0.9375; 3]);
    assert!((transform.height - 24.001).abs() < 1e-6);
    assert!((transform.height - transform.translation[1] - 22.5).abs() < 1e-6);
}

#[test]
fn rejects_extra_parts_and_unmapped_texture_slots() {
    let mut target = BTreeMap::new();
    target.insert(
        "extra".to_string(),
        TargetPart {
            pivot: [0.0; 3],
            rotation: [0.0; 3],
            scale: [1.0; 3],
            boxes: Vec::new(),
        },
    );
    assert!(!target_coverage(&target, &BTreeSet::new(), &[]).is_empty());
    let expected = BTreeSet::from([("extra".to_string(), 0)]);
    assert!(target_coverage(&target, &expected, &[]).is_empty());
    target.get_mut("extra").unwrap().boxes.push(TargetBox {
        texture: 1,
        from: [0.0; 3],
        to: [1.0; 3],
        uv: [0.0; 2],
        uv_scale: [1.0; 2],
        visible_faces: [true; 6],
        inflate: 0.0,
        mirror: false,
    });
    assert!(!target_coverage(&target, &expected, &[]).is_empty());
    assert!(target_coverage(&target, &expected, &["extra"]).is_empty());
}

fn family() -> ModelFamily {
    serde_json::from_value(serde_json::json!({
        "id": "test", "textureSize": [64, 64], "reviewed": false,
        "sourceVersion": "synthetic", "parts": [{
            "name": "head", "pivot": [0, 24, 0], "boxes": [{
                "from": [0, 16, 0], "to": [8, 24, 8], "uv": [0, 0]
            }]
        }]
    }))
    .unwrap()
}

fn compare(family: &ModelFamily) -> Vec<String> {
    let mut cache = HashMap::from([("TEST".to_string(), layer())]);
    const SPEC: AuditSpec<'static> = spec("test", &[super::layer("TEST", 0)]);
    audit_family(family, &SPEC, "unused", None, &mut cache).unwrap()
}

#[test]
fn comparator_accepts_fixture_and_rejects_each_box_mutation() {
    assert!(compare(&family()).is_empty());
    for field in [
        "from",
        "to",
        "uv",
        "uvScale",
        "visibleFaces",
        "inflate",
        "mirror",
        "texture",
        "deleted",
    ] {
        let mut family = family();
        let box_ = &mut family.parts[0].boxes[0];
        match field {
            "from" => box_.from[0] += 1.0,
            "to" => box_.to[0] += 1.0,
            "uv" => box_.uv[0] += 1.0,
            "uvScale" => box_.uv_scale[0] = 2.0,
            "visibleFaces" => box_.visible_faces[0] = false,
            "inflate" => box_.inflate += 1.0,
            "mirror" => box_.mirror = true,
            "texture" => box_.texture = 1,
            "deleted" => family.parts[0].boxes.clear(),
            _ => unreachable!(),
        }
        assert!(!compare(&family).is_empty(), "mutation {field} must fail");
    }
}

#[test]
fn comparator_rejects_extra_geometry_and_transform_changes() {
    for change in ["part", "box", "pivot", "rotation"] {
        let mut family = family();
        match change {
            "part" => {
                let mut extra = family.parts[0].clone();
                extra.name = "extra".to_string();
                family.parts.push(extra);
            }
            "box" => {
                let extra = family.parts[0].boxes[0].clone();
                family.parts[0].boxes.push(extra);
            }
            "pivot" => family.parts[0].pivot[0] += 1.0,
            "rotation" => family.parts[0].rotation[0] += 1.0,
            _ => unreachable!(),
        }
        assert!(!compare(&family).is_empty(), "mutation {change} must fail");
    }
}

#[test]
fn comparator_matches_near_equal_boxes_without_order_dependence() {
    let mut family = family();
    let mut second = family.parts[0].boxes[0].clone();
    family.parts[0].boxes[0].from[0] = 0.0005;
    second.from[0] = -0.0005;
    family.parts[0].boxes.push(second);
    let mut dump = layer();
    let mut second = layer().parts.remove(0).children.remove(0).boxes.remove(0);
    second.origin[0] = 0.001;
    second.dimensions[0] -= 0.001;
    dump.parts[0].children[0].boxes.push(second);
    let mut cache = HashMap::from([("TEST".to_string(), dump)]);
    const SPEC: AuditSpec<'static> = spec("test", &[super::layer("TEST", 0)]);
    assert!(
        audit_family(&family, &SPEC, "unused", None, &mut cache)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn comparator_rejects_unrepresented_family_translation() {
    let mut family = family();
    family.translation = [100.0, 200.0, 300.0];
    assert!(!compare(&family).is_empty());
}

#[test]
fn comparator_rejects_unrepresented_target_part_scale() {
    let mut family = family();
    family.parts[0].scale = [-1.0, 1.0, 1.0];
    assert!(!compare(&family).is_empty());
}

#[test]
fn comparator_uses_each_texture_slots_own_atlas_dimensions() {
    let mut family = family();
    family.texture_sizes.insert(1, [128, 128]);
    let mut overlay = family.parts[0].boxes[0].clone();
    overlay.texture = 1;
    family.parts[0].boxes.push(overlay);
    let mut wind = layer();
    wind.texture_width = 128;
    wind.texture_height = 128;
    let mut cache = HashMap::from([("BASE".to_string(), layer()), ("WIND".to_string(), wind)]);
    const SPEC: AuditSpec<'static> =
        spec("test", &[super::layer("BASE", 0), super::layer("WIND", 1)]);
    assert!(
        audit_family(&family, &SPEC, "unused", None, &mut cache)
            .unwrap()
            .is_empty()
    );
    family.texture_sizes.insert(1, [32, 32]);
    assert!(
        !audit_family(&family, &SPEC, "unused", None, &mut cache)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn comparator_rejects_overlay_only_rotations_and_rotated_pivots() {
    let mut family = family();
    let mut overlay = family.parts[0].boxes[0].clone();
    overlay.texture = 1;
    family.parts[0].boxes.push(overlay);
    let mut rotated = layer();
    rotated.parts[0].children[0].x_rot = std::f64::consts::FRAC_PI_2;
    let mut cache = HashMap::from([
        ("BASE".to_string(), layer()),
        ("OVERLAY".to_string(), rotated),
    ]);
    const SPEC: AuditSpec<'static> = spec(
        "test",
        &[super::layer("BASE", 0), super::layer("OVERLAY", 1)],
    );
    assert!(
        !audit_family(&family, &SPEC, "unused", None, &mut cache)
            .unwrap()
            .is_empty()
    );
    family.parts[0].rotation[0] = -90.0;
    cache.get_mut("BASE").unwrap().parts[0].children[0].x_rot = std::f64::consts::FRAC_PI_2;
    cache.get_mut("OVERLAY").unwrap().parts[0].children[0].x = 1.0;
    for box_ in &mut cache.get_mut("OVERLAY").unwrap().parts[0].children[0].boxes {
        box_.origin[0] -= 1.0;
    }
    assert!(
        !audit_family(&family, &SPEC, "unused", None, &mut cache)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn model_dump_work_dirs_are_unique_and_cleaned_up() {
    // A fixed, world-writable directory let another local user plant the class
    // that `java -cp` executes. Every run gets its own directory now.
    let first = TempWorkDir::new().unwrap();
    let second = TempWorkDir::new().unwrap();
    assert_ne!(first.path(), second.path());
    assert!(first.path().is_dir());

    let path = first.path().to_path_buf();
    drop(first);
    assert!(!path.exists(), "the work directory is removed on drop");
}
