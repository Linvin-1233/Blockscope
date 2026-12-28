use super::*;
use std::io::Write;

#[test]
fn rejects_unsafe_asset_paths() {
    let dir = tempfile::tempdir().unwrap();
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();

    assert!(source.read("assets/../secret").is_err());
    assert!(source.read("C:/secret").is_err());
    assert!(source.read("/absolute").is_err());
}

#[test]
fn rejects_oversized_directory_assets_before_reading() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("large.bin"), vec![0u8; 64]).unwrap();

    let error = read_dir(dir.path(), "large.bin", 8).unwrap_err();
    assert_eq!(error.code, MaterialErrorCode::AssetLimit);
}

struct CountingReader {
    remaining: usize,
    consumed: usize,
}

impl std::io::Read for CountingReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = self.remaining.min(buffer.len());
        buffer[..count].fill(b'x');
        self.remaining -= count;
        self.consumed += count;
        Ok(count)
    }
}

#[test]
fn bounds_reader_reads_to_the_limit_plus_one() {
    let mut reader = CountingReader {
        remaining: 64,
        consumed: 0,
    };

    let error = read_reader_limited(&mut reader, 8, "test", 64).unwrap_err();
    assert_eq!(error.code, MaterialErrorCode::AssetLimit);
    assert_eq!(
        reader.consumed, 9,
        "the reader must stop after limit + 1 bytes"
    );
}

#[test]
fn accepts_a_reader_at_the_exact_limit() {
    let reader = CountingReader {
        remaining: 8,
        consumed: 0,
    };

    let bytes = read_reader_limited(reader, 8, "test", 8).unwrap();
    assert_eq!(bytes.len(), 8);
}

#[test]
fn texture_budget_does_not_apply_to_unrelated_source_groups() {
    let source = AssetSource::new();
    let scope = source.texture_budget_scope(0);
    let independent = AssetSource::new();
    let mut textures = crate::TextureSet::for_source(&independent);
    assert!(
        textures
            .insert_generated_rgba(1, 1, || vec![255; 4])
            .is_some()
    );
    scope.check().unwrap();
}

#[test]
fn in_memory_fork_keeps_overlay_readers_independent() {
    fn pack(value: &[u8]) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut cursor);
            writer
                .start_file(
                    "assets/minecraft/test",
                    zip::write::SimpleFileOptions::default(),
                )
                .unwrap();
            writer.write_all(value).unwrap();
            writer.finish().unwrap();
        }
        cursor.into_inner()
    }
    let mut source = AssetSource::new();
    source.add_zip_bytes(pack(b"base")).unwrap();
    source.add_overlay_zip_bytes(pack(b"overlay")).unwrap();
    let mut fork = source.fork().unwrap();
    fork.add_overlay_zip_bytes(pack(b"fork")).unwrap();
    for _ in 0..2 {
        assert_eq!(
            source.read("assets/minecraft/test").unwrap().unwrap(),
            b"overlay"
        );
        assert_eq!(
            fork.read("assets/minecraft/test").unwrap().unwrap(),
            b"fork"
        );
    }
}

#[test]
fn reads_assets_from_an_in_memory_zip() {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut cursor);
        writer
            .start_file(
                "assets/minecraft/blockstates/test.json",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
        writer.write_all(b"{\"variants\":{}}").unwrap();
        writer.finish().unwrap();
    }

    let mut source = AssetSource::new();
    source.add_zip_bytes(cursor.into_inner()).unwrap();
    let bytes = source
        .read("assets/minecraft/blockstates/test.json")
        .unwrap()
        .unwrap();
    assert_eq!(bytes, b"{\"variants\":{}}");
}

#[test]
fn lists_directory_assets_under_a_prefix() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["apple.json", "bow.json"] {
        let path = dir.path().join("assets/minecraft/items").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "{}").unwrap();
    }
    let ignored = dir.path().join("assets/minecraft/models/item/apple.json");
    fs::create_dir_all(ignored.parent().unwrap()).unwrap();
    fs::write(ignored, "{}").unwrap();

    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    assert_eq!(
        source.list("assets/minecraft/items").unwrap(),
        vec![
            "assets/minecraft/items/apple.json".to_string(),
            "assets/minecraft/items/bow.json".to_string()
        ]
    );
}

#[test]
fn lists_zip_assets_under_a_prefix() {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut cursor);
        for name in [
            "assets/minecraft/items/apple.json",
            "assets/minecraft/items/bow.json",
        ] {
            writer
                .start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"{}").unwrap();
        }
        writer.finish().unwrap();
    }

    let mut source = AssetSource::new();
    source.add_zip_bytes(cursor.into_inner()).unwrap();
    assert_eq!(
        source.list("assets/minecraft/items/").unwrap(),
        vec![
            "assets/minecraft/items/apple.json".to_string(),
            "assets/minecraft/items/bow.json".to_string()
        ]
    );
}

#[test]
fn rejects_unsafe_asset_list_prefixes() {
    let source = AssetSource::new();
    assert!(source.list("../assets").is_err());
    assert!(source.list("assets//minecraft").is_err());
}

#[test]
fn rejects_oversized_zip_assets_during_decompression() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pack.zip");
    {
        let file = File::create(&path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        writer
            .start_file(
                "assets/minecraft/blockstates/big.json",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
        writer.write_all(&[b'x'; 64]).unwrap();
        writer.finish().unwrap();
    }

    let archive = open_zip(&path).unwrap();
    let error = read_zip(&archive, "assets/minecraft/blockstates/big.json", 8).unwrap_err();
    assert_eq!(error.code, MaterialErrorCode::AssetLimit);
}
