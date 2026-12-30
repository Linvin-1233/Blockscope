use super::*;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::Path;

fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = File::create(path).unwrap();
    let mut encoder = png::Encoder::new(BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(rgba).unwrap();
    writer.finish().unwrap();
}

#[test]
fn animated_texture_uses_the_first_frame() {
    let dir = tempfile::tempdir().unwrap();
    let texture = dir.path().join("assets/minecraft/textures/block/test.png");
    let mut rgba = Vec::new();
    for _ in 0..16 {
        rgba.extend(std::iter::repeat_n([255u8, 0, 0, 255], 16).flatten());
    }
    for _ in 0..16 {
        rgba.extend(std::iter::repeat_n([0u8, 255, 0, 255], 16).flatten());
    }
    write_png(&texture, 16, 32, &rgba);
    fs::write(
        texture.with_extension("png.mcmeta"),
        r#"{"animation":{"frametime":2}}"#,
    )
    .unwrap();

    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let mut textures = TextureSet::new();
    let id = textures.load(&source, "block/test").unwrap();
    assert_eq!(textures.get(id).unwrap().height, 16);

    let sample = textures
        .sample(id, [0.5, 0.5], TextureFilter::Nearest)
        .unwrap();
    assert!(sample[0] > 0.9 && sample[1] < 0.1);
}

#[test]
fn nearest_sampling_handles_in_range_edges() {
    let texture = Texture {
        width: 2,
        height: 2,
        rgba: vec![
            255, 0, 0, 255, // red
            0, 255, 0, 255, // green
            0, 0, 255, 255, // blue
            255, 255, 255, 255, // white
        ],
    };

    assert_eq!(
        texture.sample([0.0, 0.0], TextureFilter::Nearest).unwrap(),
        [1.0, 0.0, 0.0, 1.0]
    );
    assert_eq!(
        texture
            .sample([0.999_999, 0.999_999], TextureFilter::Nearest)
            .unwrap(),
        [1.0, 1.0, 1.0, 1.0]
    );
}

#[test]
fn texture_sampling_repeats_and_blends() {
    let texture = Texture {
        width: 2,
        height: 2,
        rgba: vec![
            255, 0, 0, 255, // red
            0, 255, 0, 255, // green
            0, 0, 255, 255, // blue
            255, 255, 255, 255, // white
        ],
    };

    assert_eq!(
        texture.sample([1.0, 0.0], TextureFilter::Nearest).unwrap(),
        [1.0, 0.0, 0.0, 1.0]
    );
    assert_eq!(
        texture
            .sample([0.75, 0.25], TextureFilter::Nearest)
            .unwrap(),
        [0.0, 1.0, 0.0, 1.0]
    );
    let blended = texture.sample([0.5, 0.5], TextureFilter::Linear).unwrap();
    assert!((blended[0] - 0.5).abs() < 1e-6);
    assert!((blended[1] - 0.5).abs() < 1e-6);
    assert!((blended[2] - 0.5).abs() < 1e-6);
    assert!((blended[3] - 1.0).abs() < 1e-6);
}

#[test]
fn clone_shares_texture_storage() {
    let dir = tempfile::tempdir().unwrap();
    write_png(
        &dir.path()
            .join("assets/minecraft/textures/block/shared.png"),
        1,
        1,
        &[255, 0, 0, 255],
    );
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let mut textures = TextureSet::new();
    let id = textures.load(&source, "block/shared").unwrap();
    let original = textures.get(id).unwrap() as *const Texture;

    let cloned = textures.clone();

    assert_eq!(
        cloned.get(id).unwrap() as *const Texture,
        original,
        "cloning a texture set must not copy texture storage"
    );
    assert_eq!(cloned.bytes(), textures.bytes());
    assert!(
        !std::sync::Weak::ptr_eq(&textures.identity(), &cloned.identity()),
        "a mutable clone must get a distinct cache identity"
    );
}

#[test]
fn loading_a_texture_changes_identity() {
    let dir = tempfile::tempdir().unwrap();
    let textures_dir = dir.path().join("assets/minecraft/textures/block");
    write_png(&textures_dir.join("first.png"), 1, 1, &[255, 0, 0, 255]);
    write_png(&textures_dir.join("second.png"), 1, 1, &[0, 255, 0, 255]);
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let mut textures = TextureSet::new();
    textures.load(&source, "block/first").unwrap();
    let first = textures.identity();

    textures.load(&source, "block/second").unwrap();
    let second = textures.identity();

    assert!(
        !std::sync::Weak::ptr_eq(&first, &second),
        "adding a texture must invalidate the cache identity"
    );
}

#[test]
fn transparency_is_detected_from_decoded_pixels() {
    let dir = tempfile::tempdir().unwrap();
    write_png(
        &dir.path()
            .join("assets/minecraft/textures/block/opaque.png"),
        2,
        2,
        &[255u8; 16],
    );
    write_png(
        &dir.path().join("assets/minecraft/textures/block/alpha.png"),
        2,
        2,
        &[
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 128, 255, 255, 255, 255,
        ],
    );

    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let mut textures = TextureSet::new();
    let opaque = textures.load(&source, "block/opaque").unwrap();
    let alpha = textures.load(&source, "block/alpha").unwrap();

    assert!(!textures.has_transparency(opaque));
    assert!(textures.has_transparency(alpha));
    assert!(!textures.has_transparency(u16::MAX));
}

#[test]
fn missing_texture_is_counted() {
    let dir = tempfile::tempdir().unwrap();
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let mut textures = TextureSet::new();
    assert!(textures.load(&source, "block/missing").is_none());
    assert_eq!(textures.missing(), 1);
}

#[test]
fn append_offsets_texture_ids_and_merges_metadata() {
    let mut base = TextureSet::new();
    let base_id = base.insert_rgba(1, 1, vec![255, 0, 0, 255]).unwrap();

    let mut other = TextureSet::new();
    let other_id = other.insert_rgba(1, 1, vec![0, 255, 0, 128]).unwrap();
    let before = base.identity();

    let offset = base.append(&other).unwrap();
    assert_eq!(offset, 1);
    assert_eq!(base.len(), 2);
    assert_eq!(base.get(base_id).unwrap().rgba, [255, 0, 0, 255]);
    assert_eq!(base.get(offset + other_id).unwrap().rgba, [0, 255, 0, 128]);
    assert!(base.has_transparency(offset + other_id));
    assert_eq!(base.bytes(), 8);
    assert!(
        before.upgrade().is_none(),
        "appending must invalidate the cache identity"
    );
}

#[test]
fn append_keeps_existing_lookup_ids_and_adds_new_paths() {
    let dir = tempfile::tempdir().unwrap();
    write_png(
        &dir.path().join("assets/minecraft/textures/block/base.png"),
        1,
        1,
        &[255, 0, 0, 255],
    );
    write_png(
        &dir.path().join("assets/minecraft/textures/block/other.png"),
        1,
        1,
        &[0, 255, 0, 255],
    );
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();

    let mut base = TextureSet::new();
    let base_id = base.load(&source, "block/base").unwrap();
    let mut other = TextureSet::new();
    let other_id = other.load(&source, "block/other").unwrap();

    let offset = base.append(&other).unwrap();
    base.load(&source, "block/base").unwrap();
    base.load(&source, "block/other").unwrap();
    assert_eq!(base.load(&source, "block/base"), Some(base_id));
    assert_eq!(base.load(&source, "block/other"), Some(offset + other_id));
    assert_eq!(base.missing(), 0);
}

#[test]
fn append_deduplicates_missing_paths() {
    let dir = tempfile::tempdir().unwrap();
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let mut base = TextureSet::new();
    assert!(base.load(&source, "block/missing").is_none());
    let mut other = TextureSet::new();
    assert!(other.load(&source, "block/missing").is_none());

    base.append(&other).unwrap();
    assert_eq!(base.missing(), 1);
    assert_eq!(base.missing_paths(), ["block/missing"]);
}

#[test]
fn inserts_raw_rgba_textures_and_updates_identity() {
    let mut textures = TextureSet::new();
    let before = textures.identity();

    let id = textures
        .insert_rgba(1, 1, vec![255, 255, 255, 255])
        .unwrap();
    assert_eq!(textures.get(id).unwrap().rgba, [255, 255, 255, 255]);
    assert!(!textures.has_transparency(id));
    assert_eq!(textures.bytes(), 4);
    // The weak identity changes when a texture is inserted.
    assert!(before.upgrade().is_none());
    assert!(textures.identity().upgrade().is_some());

    let alpha = textures
        .insert_rgba(1, 1, vec![255, 255, 255, 128])
        .unwrap();
    assert!(textures.has_transparency(alpha));
    assert_eq!(textures.bytes(), 8);
}

#[test]
fn mipmaps_reserve_before_generation_and_count_once_across_requests() {
    let source = AssetSource::new();
    let mut textures = TextureSet::for_source(&source);
    let scope = source.texture_budget_scope(1024);
    let id = textures.insert_rgba(16, 16, vec![255; 1024]).unwrap();
    let footprint = [0.125; 2];
    assert!(textures.minified(id, footprint).is_none());
    assert_eq!(
        scope.check().unwrap_err().code,
        crate::MaterialErrorCode::AssetLimit
    );
    assert_eq!(textures.bytes(), 1024);
    drop(scope);

    let scope = source.texture_budget_scope(1280);
    scope.reserve_existing(textures.bytes()).unwrap();
    for _ in 0..2 {
        assert_eq!(textures.minified(id, footprint).unwrap().rgba.len(), 256);
        assert_eq!(textures.bytes(), 1280);
    }
    assert_eq!(textures.clone().bytes(), 1024);
    scope.check().unwrap();
}

#[test]
fn budget_rejects_decoded_size_before_reading_pixel_data() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assets/minecraft/textures/block/large.png");
    write_png(&path, 64, 64, &vec![0; 64 * 64 * 4]);
    // A valid header followed by no image data still hits the budget, not
    // the decoder's missing-data fallback.
    let mut bytes = fs::read(&path).unwrap();
    bytes.truncate(33);
    fs::write(&path, bytes).unwrap();
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let scope = source.texture_budget_scope(1024);
    let mut textures = TextureSet::for_source(&source);

    assert!(textures.load(&source, "block/large").is_none());
    assert_eq!(
        scope.check().unwrap_err().code,
        crate::MaterialErrorCode::AssetLimit
    );
    assert!(textures.is_empty());
    assert_eq!(textures.missing(), 0);
}

#[test]
fn budget_is_shared_by_forks_and_recovers_in_a_later_request() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assets/minecraft/textures/block/pixel.png");
    write_png(&path, 1, 1, &[10, 20, 30, 255]);
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let fork = source.fork().unwrap();
    let mut first = TextureSet::for_source(&source);
    let mut second = TextureSet::for_source(&fork);
    {
        let scope = source.texture_budget_scope(4);
        first.load(&source, "block/pixel").unwrap();
        assert!(second.load(&fork, "block/pixel").is_none());
        assert_eq!(
            scope.check().unwrap_err().code,
            crate::MaterialErrorCode::AssetLimit
        );
        assert_eq!(second.missing(), 0);
    }
    let scope = source.texture_budget_scope(8);
    scope.reserve_existing(first.bytes()).unwrap();
    let id = second.load(&fork, "block/pixel").unwrap();
    assert_eq!(second.get(id).unwrap().rgba, [10, 20, 30, 255]);
    scope.check().unwrap();
}

#[test]
fn budget_charges_allocations_not_texture_sharing() {
    let source = AssetSource::new();
    let scope = source.texture_budget_scope(8);
    let mut original = TextureSet::for_source(&source);
    original
        .insert_generated_rgba(1, 1, || vec![255; 4])
        .unwrap();
    let cloned = original.clone();
    let mut merged = TextureSet::for_source(&source);
    merged.append(&cloned).unwrap();
    merged.append_texture(&original, 0).unwrap();
    merged.insert_generated_rgba(1, 1, || vec![127; 4]).unwrap();
    scope.check().unwrap();
    assert!(
        merged
            .insert_generated_rgba(1, 1, || panic!("over-budget allocation"))
            .is_none()
    );
    assert_eq!(
        scope.check().unwrap_err().code,
        crate::MaterialErrorCode::AssetLimit
    );
}

#[test]
fn nested_scopes_keep_the_original_cap_and_sticky_failure() {
    let source = AssetSource::new();
    let outer = source.texture_budget_scope(4);
    assert!(outer.is_outermost());
    outer.reserve_existing(4).unwrap();
    {
        let inner = source.texture_budget_scope(1024);
        assert!(!inner.is_outermost());
        assert!(inner.reserve_existing(1).is_err());
    }
    assert_eq!(
        outer.check().unwrap_err().code,
        crate::MaterialErrorCode::AssetLimit
    );
    drop(outer);
    let fresh = source.texture_budget_scope(4);
    fresh.reserve_existing(4).unwrap();
    fresh.check().unwrap();
}

#[test]
fn rgb_png_expands_in_place_at_the_exact_decoded_budget() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assets/minecraft/textures/block/rgb.png");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    {
        let mut encoder = png::Encoder::new(BufWriter::new(File::create(&path).unwrap()), 2, 1);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&[10, 20, 30, 40, 50, 60])
            .unwrap();
    }
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let scope = source.texture_budget_scope(8);
    let mut textures = TextureSet::for_source(&source);

    let id = textures.load(&source, "block/rgb").unwrap();
    assert_eq!(
        textures.get(id).unwrap().rgba,
        [10, 20, 30, 255, 40, 50, 60, 255]
    );
    assert_eq!(textures.bytes(), 8);
    scope.check().unwrap();
}

#[test]
fn failed_png_decode_releases_its_uncommitted_reservation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assets/minecraft/textures/block/pixel.png");
    write_png(&path, 1, 1, &[10, 20, 30, 255]);
    let mut invalid = fs::read(&path).unwrap();
    invalid.truncate(33);
    fs::write(path.with_file_name("invalid.png"), invalid).unwrap();
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let scope = source.texture_budget_scope(4);
    let mut textures = TextureSet::for_source(&source);

    assert!(textures.load(&source, "block/invalid").is_none());
    textures.load(&source, "block/pixel").unwrap();
    scope.check().unwrap();
}

#[test]
fn texture_read_errors_remain_distinguishable_and_are_not_cached_as_missing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assets/minecraft/textures/block/pixel.png");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    File::create(&path)
        .unwrap()
        .set_len(8 * 1024 * 1024 + 1)
        .unwrap();
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let mut textures = TextureSet::for_source(&source);
    {
        let scope = source.texture_budget_scope(4);
        assert!(textures.load(&source, "block/pixel").is_none());
        let error = scope.check().unwrap_err();
        assert_eq!(error.code, crate::MaterialErrorCode::AssetLimit);
        assert!(!error.message.contains("request limit"));
        assert_eq!(textures.missing(), 0);
    }
    write_png(&path, 1, 1, &[10, 20, 30, 255]);
    let scope = source.texture_budget_scope(4);
    textures.load(&source, "block/pixel").unwrap();
    scope.check().unwrap();
}

#[test]
fn archive_read_errors_keep_their_original_error_code() {
    let asset = "assets/minecraft/textures/block/pixel.png";
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .start_file(
            asset,
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored),
        )
        .unwrap();
    writer.write_all(b"pixel contents").unwrap();
    let mut bytes = writer.finish().unwrap().into_inner();
    let offset = bytes
        .windows(b"pixel contents".len())
        .position(|bytes| bytes == b"pixel contents")
        .unwrap();
    bytes[offset] ^= 1; // Leave the original ZIP CRC to force a read error.
    let mut source = AssetSource::new();
    source.add_zip_bytes(bytes).unwrap();
    let expected = source.read(asset).unwrap_err();
    assert_eq!(expected.code, crate::MaterialErrorCode::AssetReadFailed);
    let scope = source.texture_budget_scope(4);
    let mut textures = TextureSet::for_source(&source);

    assert!(textures.load(&source, "block/pixel").is_none());
    assert_eq!(scope.check().unwrap_err(), expected);
    assert_eq!(textures.missing(), 0);
}

#[test]
fn material_fallback_after_budget_failure_is_not_persistently_cached() {
    use blockscope_mesh::{BlockCatalog, NO_TEXTURE};
    use blockscope_scene::BlockStateKey;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("assets/minecraft/textures/block/stone.png");
    write_png(&path, 1, 1, &[10, 20, 30, 255]);
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let materials = crate::MaterialSet::open(source).unwrap();
    let state = BlockStateKey::simple("minecraft:stone");
    {
        let scope = materials.source().texture_budget_scope(3);
        materials.resolve(&state);
        assert_eq!(
            scope.check().unwrap_err().code,
            crate::MaterialErrorCode::AssetLimit
        );
        assert!(materials.info_for(&state).is_none());
        assert_eq!(materials.textures().missing(), 0);
    }
    let scope = materials.source().texture_budget_scope(4);
    let resolved = materials.resolve(&state);
    assert!(
        resolved
            .model
            .quads
            .iter()
            .any(|quad| quad.texture != NO_TEXTURE)
    );
    assert!(materials.info_for(&state).unwrap().textured);
    scope.check().unwrap();
}

#[test]
fn raw_texture_insertion_obeys_the_request_budget() {
    let source = AssetSource::new();
    let scope = source.texture_budget_scope(3);
    let mut textures = TextureSet::for_source(&source);
    assert!(textures.insert_rgba(1, 1, vec![255; 4]).is_none());
    assert!(textures.is_empty());
    assert_eq!(
        scope.check().unwrap_err().code,
        crate::MaterialErrorCode::AssetLimit
    );
}

#[test]
fn rejects_unsafe_texture_namespaces_without_missing_cache_entries() {
    let source = AssetSource::new();
    let mut textures = TextureSet::for_source(&source);
    for path in [
        "../other:block/test",
        "..:block/test",
        "Upper:block/test",
        "a/b:block/test",
        "x:../test",
    ] {
        assert!(textures.load(&source, path).is_none());
    }
    assert_eq!(textures.missing(), 0);
}

#[test]
fn alias_loading_shares_a_previously_loaded_texture_at_the_budget_cap() {
    let dir = tempfile::tempdir().unwrap();
    write_png(
        &dir.path().join("assets/minecraft/textures/block/pixel.png"),
        1,
        1,
        &[10, 20, 30, 255],
    );
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let scope = source.texture_budget_scope(4);
    let mut textures = TextureSet::for_source(&source);
    let id = textures.load(&source, "block/pixel").unwrap();

    assert_eq!(
        textures.load_either(&source, "block/old", "minecraft:textures/block/pixel"),
        Some(id)
    );
    assert_eq!(textures.bytes(), 4);
    assert_eq!(textures.missing(), 0);
    scope.check().unwrap();
}

#[test]
fn rejects_invalid_raw_rgba_textures() {
    let mut textures = TextureSet::new();
    assert!(textures.insert_rgba(0, 1, Vec::new()).is_none());
    assert!(textures.insert_rgba(1, 1, vec![0; 3]).is_none());
    assert!(
        textures
            .insert_rgba(MAX_TEXTURE_SIZE + 1, 1, vec![0; 4])
            .is_none()
    );
}
