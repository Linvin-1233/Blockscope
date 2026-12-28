use super::{RawLayer, normalize_layer};

fn dump(json: &str) -> RawLayer {
    serde_json::from_str(json).unwrap()
}

#[test]
fn normalizes_root_scale_and_offset_to_y_up() {
    let layer = dump(
        r#"{
                "textureWidth": 64,
                "textureHeight": 64,
                "parts": [{
                    "name": "root", "x": 0.0, "y": 1.501, "z": 0.0,
                    "xRot": 0.0, "yRot": 0.0, "zRot": 0.0,
                    "xScale": 0.9375, "yScale": 0.9375, "zScale": 0.9375,
                    "boxes": [],
                    "children": [{
                        "name": "head", "x": 0.0, "y": 0.0, "z": 0.0,
                        "xRot": 0.0, "yRot": 0.0, "zRot": 0.0,
                        "boxes": [{
                            "origin": [-4.0, -10.0, -4.0],
                            "dimensions": [8.0, 10.0, 8.0],
                            "grow": [0.0, 0.0, 0.0],
                            "mirror": false, "u": 0.0, "v": 0.0
                        }],
                        "children": []
                    }]
                }]
            }"#,
    );
    // Preserve the coordinate checks independently; scaled cube UVs are
    // deliberately rejected until the DSL retains their original size.
    let root = super::RootTransform::from_layer(&layer).unwrap();
    assert!((root.height - root.translation[1] - 22.5).abs() < 1e-6);
    assert!((root.height - root.translation[1] + 10.0 * root.scale[1] - 31.875).abs() < 1e-6);
    assert!((-4.0 * root.scale[0] + root.translation[0] + 3.75).abs() < 1e-6);
    assert!(normalize_layer(&layer, 0.0).is_err());
}

#[test]
fn normalizes_rotations_for_y_up() {
    let layer = dump(
        r#"{
                "textureWidth": 64,
                "textureHeight": 64,
                "parts": [{
                    "name": "root", "x": 0.0, "y": 0.0, "z": 0.0,
                    "xRot": 0.0, "yRot": 0.0, "zRot": 0.0,
                    "boxes": [], "children": [{
                        "name": "head", "x": 0.0, "y": 0.0, "z": 0.0,
                        "xRot": -1.5707964, "yRot": 0.0, "zRot": 0.5235988,
                        "boxes": [], "children": []
                    }]
                }]
            }"#,
    );
    let parts = normalize_layer(&layer, 0.0).unwrap();
    let head = &parts["head"];
    assert!((head.rotation[0] - 90.0).abs() < 1e-3);
    assert!((head.rotation[2] + 30.0).abs() < 1e-3);
}
