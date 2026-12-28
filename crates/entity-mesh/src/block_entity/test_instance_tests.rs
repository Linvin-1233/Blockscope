use super::tests::*;
use super::*;
use blockscope_nbt::NbtTagType;

#[test]
fn remote_test_marker_geometry_keeps_page_local_precision_and_page_limits() {
    let mut error = NbtCompound::default();
    error.insert("pos".into(), NbtValue::IntArray(vec![1_000_015, 34, -56]));
    error.insert("text".into(), NbtValue::String("witness".into()));
    let mut data = NbtCompound::default();
    data.insert(
        "errors".into(),
        list(vec![NbtValue::Compound(error)], NbtTagType::Compound),
    );
    let mut scene = scene("minecraft:test_instance_block", data);
    scene.metadata.original_origin = Some([10, 24, -66]);
    let mut mesh = empty_mesh(&scene);
    let limits = EntityMeshLimits {
        max_pages: 1,
        ..Default::default()
    };
    let source = AssetSource::new();
    append(&scene, &source, &mut mesh, &limits).unwrap();
    assert_eq!(mesh.statistics.quads, 6);
    let page = &mesh.pages[0];
    assert!((page.origin[0] - 1_000_000).abs() <= 16);
    let x = page
        .quads
        .iter()
        .flat_map(|quad| quad.positions(page))
        .map(|p| f64::from(p[0]) + f64::from(page.origin[0]) - 1_000_005.0);
    let (min, max) = x.fold((f64::INFINITY, f64::NEG_INFINITY), |(min, max), x| {
        (min.min(x), max.max(x))
    });
    assert!((min - -0.02).abs() < 1e-5 && (max - 1.02).abs() < 1e-5);
    let limits = EntityMeshLimits {
        max_pages: 0,
        ..limits
    };
    let error = append(&scene, &source, &mut empty_mesh(&scene), &limits).unwrap_err();
    assert_eq!(error.code, crate::EntityMeshErrorCode::Limit);

    scene.metadata.original_origin = Some([i32::MIN, 24, -66]);
    let error = append(
        &scene,
        &source,
        &mut empty_mesh(&scene),
        &Default::default(),
    )
    .unwrap_err();
    assert_eq!(error.code, crate::EntityMeshErrorCode::Coordinate);
}
