use blockscope_entity::Attachment;
use blockscope_entity_mesh::{Transform, item_attachment_quads};
use blockscope_item::{ItemDisplayContext, ItemRenderContext, ItemRenderer, ItemStack};
use blockscope_material::AssetSource;
use blockscope_nbt::{NbtCompound, NbtValue};
use blockscope_scene::Entity;
use std::fs;

#[test]
fn empty_saved_hand_stacks_do_not_create_items_or_missing_resource_errors() {
    let attachment: Attachment = serde_json::from_value(
        serde_json::json!({"kind":"item", "source":"held", "itemContext":"ground"}),
    )
    .unwrap();
    for (id, count) in [
        ("minecraft:stone", 0),
        ("minecraft:stone", -1),
        ("minecraft:air", 1),
    ] {
        let entity = Entity {
            id: "minecraft:fox".into(),
            local_pos: [0.0; 3],
            rotation: [0.0; 2],
            motion: None,
            data: NbtCompound {
                entries: [(
                    "held".into(),
                    NbtValue::Compound(NbtCompound {
                        entries: [
                            ("id".into(), NbtValue::String(id.into())),
                            ("count".into(), NbtValue::Int(count)),
                        ]
                        .into(),
                    }),
                )]
                .into(),
            },
        };
        let output =
            item_attachment_quads(&attachment, &entity, None, 0, 4903, Transform::IDENTITY);
        assert!(output.quads.is_empty());
        assert!(
            !output.missing_item,
            "empty stacks are not missing resources"
        );
        assert!(!output.missing_special_handler);
    }
}

#[test]
fn hand_attachment_uses_third_person_display_and_original_hand_layer_matrix() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assets/minecraft/models/item/probe.json");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        path,
        r##"{"textures":{"all":"item/probe"},"display":{
        "fixed":{"scale":[3,3,3]},
        "thirdperson_righthand":{"rotation":[10,20,30],"translation":[1,2,3],"scale":[0.5,0.6,0.7]},
        "thirdperson_lefthand":{"rotation":[40,50,60],"translation":[4,5,6],"scale":[0.7,0.8,0.9]}},
        "elements":[{"from":[2,3,4],"to":[7,11,13],"faces":{"north":{"texture":"#all"}}}]}"##,
    )
    .unwrap();
    let texture = dir.path().join("assets/minecraft/textures/item/probe.png");
    fs::create_dir_all(texture.parent().unwrap()).unwrap();
    let file = std::fs::File::create(texture).unwrap();
    let mut encoder = png::Encoder::new(file, 16, 16);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&[255; 1024])
        .unwrap();
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let mut renderer = ItemRenderer::open(source).unwrap();
    let stack = ItemStack::from_nbt(
        &NbtValue::Compound(NbtCompound {
            entries: [
                ("id".into(), NbtValue::String("minecraft:probe".into())),
                ("Count".into(), NbtValue::Byte(1)),
            ]
            .into(),
        }),
        3465,
    )
    .unwrap();
    renderer.prepare(&stack, 3465);
    let items = renderer.snapshot();
    let entity = Entity {
        id: "minecraft:test".into(),
        local_pos: [0.0; 3],
        rotation: [0.0; 2],
        motion: None,
        data: NbtCompound {
            entries: [(
                "held".into(),
                NbtValue::Compound(NbtCompound {
                    entries: [
                        ("id".into(), NbtValue::String("minecraft:probe".into())),
                        ("Count".into(), NbtValue::Byte(1)),
                    ]
                    .into(),
                }),
            )]
            .into(),
        },
    };
    for (name, context, side) in [
        (
            "third_person_right_hand",
            ItemDisplayContext::ThirdPersonRightHand,
            1.0,
        ),
        (
            "third_person_left_hand",
            ItemDisplayContext::ThirdPersonLeftHand,
            -1.0,
        ),
    ] {
        let attachment: Attachment = serde_json::from_value(
            serde_json::json!({"kind":"item", "source":"held", "itemContext":name}),
        )
        .unwrap();
        let parent = Transform::rotation_z(15.0).then(Transform::translation([2.0, 3.0, 4.0]));
        let actual = item_attachment_quads(&attachment, &entity, Some(&items), 0, 3465, parent);
        assert!(!actual.missing_item);
        let mesh = items.resolve(
            &stack,
            3465,
            &ItemRenderContext {
                display_context: context,
                ..Default::default()
            },
        );
        assert_eq!(actual.quads.len(), mesh.quads.len());
        for (quad, reference) in actual.quads.iter().zip(mesh.quads.iter()) {
            for (p, reference) in quad
                .positions
                .iter()
                .zip(reference.vertices.into_iter().rev())
            {
                // Original T * Rx(-90) * Ry(180) * T(hand/16), then Y-up conversion.
                let [x, y, z] = reference.map(f64::from);
                let expected =
                    parent.apply_point([-16.0 * x - side, 16.0 * z - 10.0, -16.0 * y - 2.0]);
                for axis in 0..3 {
                    assert!(
                        (p[axis] - expected[axis]).abs() < 1e-5,
                        "{name}: {p:?} vs {expected:?}"
                    );
                }
            }
        }
    }
}
