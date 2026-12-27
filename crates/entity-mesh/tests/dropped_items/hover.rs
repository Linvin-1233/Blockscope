use super::*;

#[test]
fn drop_hover_uses_the_first_selected_ground_scale_before_1_21_5() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    pack(root);
    write(
        root,
        "models/item/first",
        r#"{"parent":"item/apple",
          "display":{"ground":{"translation":[0,3,0],"scale":[0.5,0.25,0.5]}}}"#,
    );
    write(
        root,
        "items/layered",
        r#"{"model":{"type":"minecraft:select","property":"minecraft:display_context",
          "cases":[{"when":"ground","model":{"type":"minecraft:composite","models":[
            {"type":"minecraft:empty"},
            {"type":"minecraft:model","model":"minecraft:item/first"},
            {"type":"minecraft:model","model":"minecraft:item/stone"}
          ]}}],
          "fallback":{"type":"minecraft:model","model":"minecraft:item/stone"}}}"#,
    );
    write(
        root,
        "items/conduit",
        r#"{"model":{"type":"minecraft:special","base":"minecraft:item/first",
          "model":{"type":"minecraft:conduit"}}}"#,
    );
    write(
        root,
        "models/item/unscaled",
        r#"{"parent":"item/generated","textures":{"layer0":"item/apple"}}"#,
    );

    let catalog = catalog();
    // The first selected layer uses Y scale 1/4; the later cube owns the
    // minimum Y. The legacy lift and the modern bounds therefore disagree.
    for (id, version, modern, count, expected_lift) in [
        ("layered", 4189, true, 1, 0.1625),
        ("layered", 4189, true, 33, 0.1625),
        ("conduit", 4189, true, 1, 0.1625),
        ("unscaled", 3700, false, 1, 0.35),
        ("layered", 4325, true, 1, 0.4125),
        ("layered", 4190, true, 1, 0.4125),
    ] {
        let scene = scene(entity(id, count, modern), version);
        let snapshot = prepare(root, &scene, &catalog);
        let entity = &scene.regions[0].entities[0];
        let resolved = catalog.resolve(entity, version);
        let VariantModel::Item(variant) = &resolved.variant.model else {
            panic!("not item")
        };
        let base = snapshot.resolve(
            &collect_item_stacks(&scene, &catalog)[0].0,
            version,
            &ItemRenderContext {
                display_context: ItemDisplayContext::Ground,
                ..Default::default()
            },
        );
        let output = item_entity_quads(
            variant,
            entity,
            Some(&snapshot),
            0,
            version,
            Transform::IDENTITY,
        );
        assert!(!base.quads.is_empty());
        assert!(!output.missing_item);
        assert!(!output.missing_special_handler);
        assert_eq!(output.special, id == "conduit");
        let copies = if count == 1 { 1 } else { 4 };
        assert_eq!(output.quads.len(), copies * base.quads.len());
        for (index, copy) in output.quads.chunks_exact(base.quads.len()).enumerate() {
            let jitter_y = [0.0, 0.04, 0.08, -0.04][index];
            for (quad, model) in copy.iter().zip(&base.quads) {
                for (actual, local) in quad.positions.iter().zip(model.vertices) {
                    let lift = actual[1] - f64::from(local[1]);
                    let expected = expected_lift + jitter_y;
                    assert!(
                        (lift - expected).abs() < 1e-6,
                        "{id} {version} x{count} copy {index}: lift {lift} != {expected}"
                    );
                }
            }
        }
    }
}
