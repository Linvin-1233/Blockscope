use blockscope_item::{
    ItemDisplayContext, ItemMeshKind, ItemRenderContext, ItemRenderer, ItemStack,
    SpecialItemHandlers, scan_coverage,
};
use blockscope_material::{AssetSource, TextureSet};
use blockscope_nbt::{NbtCompound, NbtValue};
use std::path::Path;

#[test]
#[ignore = "requires MINECRAFT_CLIENT_JAR"]
fn scans_a_real_client_jar() {
    let path = std::env::var("MINECRAFT_CLIENT_JAR").expect("MINECRAFT_CLIENT_JAR");
    let data_version = std::env::var("MINECRAFT_DATA_VERSION")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(4903);
    let mut source = AssetSource::new();
    source.add_jar(Path::new(&path)).unwrap();

    let report = scan_coverage(
        source.fork().unwrap(),
        data_version,
        SpecialItemHandlers::default(),
    )
    .unwrap();
    assert!(report.total > 1000);
    assert_eq!(report.missing, 0);
    assert_eq!(report.unsupported_definitions, 0);
    assert_eq!(report.unsupported_properties, 0);
    if matches!(data_version, 4903 | 5023) {
        check_selected_trim_palettes(&source, data_version);
        assert_eq!(report.missing_texture_paths, Vec::<String>::new());
        assert_eq!(report.missing_special_handlers, 0);
    }
    if matches!(data_version, 4671 | 4903) {
        check_selected_special_atlases(&source, data_version);
    }
}

fn check_selected_special_atlases(source: &AssetSource, version: i32) {
    let mut renderer = ItemRenderer::open(source.fork().unwrap()).unwrap();
    let mut reference = TextureSet::for_source(source);
    let paths = if version == 4671 {
        ["entity/shield_base_nopattern", "entity/trident"]
    } else {
        [
            "entity/shield/shield_base_nopattern",
            "entity/trident/trident",
        ]
    };
    for (id, path) in ["minecraft:shield", "minecraft:trident"]
        .into_iter()
        .zip(paths)
    {
        let mut data = NbtCompound::default();
        data.insert("id".into(), NbtValue::String(id.into()));
        let stack = ItemStack::from_compound(&data).unwrap();
        renderer.prepare(&stack, version);
        let snapshot = renderer.snapshot();
        // Trident selects the flat item sprite in GUI, ground and fixed contexts.
        let ctx = ItemRenderContext {
            display_context: ItemDisplayContext::ThirdPersonRightHand,
            ..Default::default()
        };
        let mesh = snapshot.resolve(&stack, version, &ctx);
        assert_eq!(mesh.kind, ItemMeshKind::Special);
        let expected = reference.load(source, path).unwrap();
        let expected = reference.get(expected).unwrap();
        assert!(!mesh.quads.is_empty());
        for quad in &mesh.quads {
            let selected = snapshot.textures().get(quad.texture).unwrap();
            assert_eq!(
                (selected.width, selected.height),
                (expected.width, expected.height)
            );
            assert_eq!(selected.rgba, expected.rgba, "{id} in {version}");
        }
    }
}

fn check_selected_trim_palettes(source: &AssetSource, version: i32) {
    let mut renderer = ItemRenderer::open(source.fork().unwrap()).unwrap();
    let mut reference = TextureSet::for_source(source);
    let (key, palette_dir) = if version == 5023 {
        ("palettes/trim_base", "palettes/trim")
    } else {
        ("trims/color_palettes/trim_palette", "trims/color_palettes")
    };
    let key = reference.load(source, key).unwrap();
    // Independently identify each palette entry by vanilla's ordered gray ramp.
    assert_eq!(
        reference.get(key).unwrap().rgba,
        [224, 192, 160, 128, 96, 64, 32, 0]
            .map(|v| [v, v, v, 255])
            .as_flattened()
    );

    let palettes = [
        "amethyst",
        "copper",
        "copper_darker",
        "diamond",
        "diamond_darker",
        "emerald",
        "gold",
        "gold_darker",
        "iron",
        "iron_darker",
        "lapis",
        "netherite",
        "netherite_darker",
        "quartz",
        "redstone",
        "resin",
    ];
    for part in ["helmet", "chestplate", "leggings", "boots"] {
        let mask = reference
            .load(source, &format!("trims/items/{part}_trim"))
            .unwrap();
        for palette in palettes {
            let (base, material) = if let Some(material) = palette.strip_suffix("_darker") {
                (
                    if material == "gold" {
                        "golden"
                    } else {
                        material
                    },
                    material,
                )
            } else {
                ("leather", palette)
            };
            let target = reference
                .load(source, &format!("{palette_dir}/{palette}"))
                .unwrap();
            let target = reference.get(target).unwrap().rgba.as_chunks::<4>().0;
            let mask = reference.get(mask).unwrap();
            let mut trim = NbtCompound::default();
            trim.insert(
                "material".into(),
                NbtValue::String(format!("minecraft:{material}")),
            );
            let mut components = NbtCompound::default();
            components.insert("minecraft:trim".into(), NbtValue::Compound(trim));
            let mut stack = NbtCompound::default();
            stack.insert(
                "id".into(),
                NbtValue::String(format!("minecraft:{base}_{part}")),
            );
            stack.insert("components".into(), NbtValue::Compound(components));
            let stack = ItemStack::from_compound(&stack).unwrap();
            renderer.prepare(&stack, version);
            let snapshot = renderer.snapshot();
            let mesh = snapshot.resolve(&stack, version, &ItemRenderContext::default());
            let quad = mesh.quads.last().expect("armor has generated geometry");
            let sprite = snapshot.textures().get(quad.texture).unwrap_or_else(|| {
                panic!("missing selected trim sprite for {base}_{part} with {palette}")
            });
            assert_eq!((sprite.width, sprite.height), (mask.width, mask.height));
            let expected: Vec<_> = mask
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .map(|pixel| match pixel {
                    [_, _, _, 0] => *pixel,
                    [gray, _, _, 255] => target[usize::from((224 - gray) / 32)],
                    _ => panic!("unexpected official trim mask pixel {pixel:?}"),
                })
                .collect();
            assert_eq!(
                sprite.rgba,
                expected.as_flattened(),
                "{base}_{part} with {palette}"
            );
        }
    }
    assert!(renderer.textures().missing_paths().is_empty());
}
