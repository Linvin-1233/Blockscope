use blockscope_item::{DEPTH_CLUSTER_VERSION, ItemRenderer, ItemStack, LEGACY_CLUSTER_VERSION};
use blockscope_material::AssetSource;
use blockscope_nbt::{NbtCompound, NbtValue};
use std::fs;
use std::path::Path;

const REGISTRY: &str = "reports/registries.json";
const COMPONENTS: &str = "reports/minecraft/components/item/stone.json";

fn write(root: &Path, path: &str, contents: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

fn version(root: &Path, version: i32) {
    write(
        root,
        "version.json",
        &format!(r#"{{"world_version":{version}}}"#),
    );
}

fn base_pack(root: &Path) {
    version(root, DEPTH_CLUSTER_VERSION);
    write(
        root,
        REGISTRY,
        r#"{"minecraft:item":{"entries":{"minecraft:stone":{"protocol_id":1}}}}"#,
    );
    write(root, COMPONENTS, r#"{"components":{}}"#);
}

fn damaged_stone(name: String) -> ItemStack {
    let mut components = NbtCompound::default();
    components.insert("minecraft:custom_name".into(), NbtValue::String(name));
    components.insert("minecraft:damage".into(), NbtValue::Int(7));
    let mut stack = NbtCompound::default();
    stack.insert("id".into(), NbtValue::String("minecraft:stone".into()));
    stack.insert("count".into(), NbtValue::Int(2));
    stack.insert("components".into(), NbtValue::Compound(components));
    ItemStack::from_compound(&stack).unwrap()
}

#[test]
fn default_damage_comes_only_from_the_registry_layer() {
    for (version, components_path, base_defaults, overlay_defaults) in [
        (
            3837,
            "reports/items.json",
            r#"{"minecraft:stone":{"components":[]}}"#,
            r#"{"minecraft:stone":{"components":[{"type":"minecraft:max_damage","value":5}]}}"#,
        ),
        (
            4556,
            "reports/items.json",
            r#"{"minecraft:stone":{"components":{}}}"#,
            r#"{"minecraft:stone":{"components":{"minecraft:max_damage":5}}}"#,
        ),
        (
            4671,
            "reports/items.json",
            r#"{"minecraft:stone":{"components":{}}}"#,
            r#"{"minecraft:stone":{"components":{"minecraft:max_damage":5}}}"#,
        ),
        (
            DEPTH_CLUSTER_VERSION,
            COMPONENTS,
            r#"{"components":{}}"#,
            r#"{"components":{"minecraft:max_damage":5}}"#,
        ),
    ] {
        let base = tempfile::tempdir().unwrap();
        let overlay = tempfile::tempdir().unwrap();
        write(
            base.path(),
            REGISTRY,
            r#"{"minecraft:item":{"entries":{"minecraft:stone":{"protocol_id":1}}}}"#,
        );
        self::version(base.path(), version);
        self::version(overlay.path(), version);
        write(base.path(), components_path, base_defaults);
        write(overlay.path(), components_path, overlay_defaults);
        let mut source = AssetSource::new();
        source.add_dir(base.path()).unwrap();
        source.add_overlay_dir(overlay.path()).unwrap();
        let mut renderer = ItemRenderer::open(source).unwrap();
        let stack = damaged_stone("base defaults".into());
        renderer.prepare(&stack, version);
        assert_eq!(
            renderer.snapshot().stack_cluster_seed(&stack, version),
            Some(1),
            "{version}"
        );

        // Without defaults from the selected layer, the seed is unproven.
        fs::remove_file(base.path().join(components_path)).unwrap();
        let mut source = AssetSource::new();
        source.add_dir(base.path()).unwrap();
        source.add_overlay_dir(overlay.path()).unwrap();
        let mut renderer = ItemRenderer::open(source).unwrap();
        renderer.prepare(&stack, version);
        let snapshot = renderer.snapshot();
        assert_eq!(
            snapshot.stack_cluster_seed(&stack, version),
            None,
            "{version}"
        );
    }
}

#[test]
fn wrong_version_is_skipped_before_reading_its_oversized_registry() {
    let base = tempfile::tempdir().unwrap();
    let overlay = tempfile::tempdir().unwrap();
    base_pack(base.path());
    version(overlay.path(), LEGACY_CLUSTER_VERSION);
    fs::create_dir_all(overlay.path().join("reports")).unwrap();
    fs::File::create(overlay.path().join(REGISTRY))
        .unwrap()
        .set_len(8 * 1024 * 1024 + 1)
        .unwrap();
    let mut source = AssetSource::new();
    source.add_dir(base.path()).unwrap();
    source.add_overlay_dir(overlay.path()).unwrap();
    let mut renderer = ItemRenderer::open(source).unwrap();
    let stack = damaged_stone("wrong-version overlay".into());
    renderer.prepare(&stack, DEPTH_CLUSTER_VERSION);
    let snapshot = renderer.snapshot();
    assert_eq!(
        snapshot.stack_cluster_seed(&stack, DEPTH_CLUSTER_VERSION),
        Some(1)
    );
}

#[test]
fn differently_named_stacks_reuse_the_item_default() {
    let base = tempfile::tempdir().unwrap();
    base_pack(base.path());
    write(
        base.path(),
        COMPONENTS,
        r#"{"components":{"minecraft:max_damage":5}}"#,
    );
    let mut source = AssetSource::new();
    source.add_dir(base.path()).unwrap();
    let mut renderer = ItemRenderer::open(source).unwrap();
    let stacks: Vec<_> = (0..20)
        .map(|index| damaged_stone(index.to_string()))
        .collect();
    renderer.prepare(&stacks[0], DEPTH_CLUSTER_VERSION);
    // Readers cached by item ID no longer need either file.
    fs::remove_file(base.path().join(COMPONENTS)).unwrap();
    fs::remove_file(base.path().join("version.json")).unwrap();
    for stack in &stacks[1..] {
        renderer.prepare(stack, DEPTH_CLUSTER_VERSION);
    }
    let snapshot = renderer.snapshot();
    for stack in &stacks {
        assert_eq!(
            snapshot.stack_cluster_seed(stack, DEPTH_CLUSTER_VERSION),
            Some(6)
        );
    }

    let mut less_damaged = damaged_stone("less damage".into());
    less_damaged
        .components
        .insert("minecraft:damage".into(), NbtValue::Int(2));
    renderer.prepare(&less_damaged, DEPTH_CLUSTER_VERSION);
    let snapshot = renderer.snapshot();
    assert_eq!(
        snapshot.stack_cluster_seed(&less_damaged, DEPTH_CLUSTER_VERSION),
        Some(3)
    );
}
