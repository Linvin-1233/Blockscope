use blockscope_material::{AssetSource, MaterialSet};
use blockscope_mesh::{BlockCatalog, NO_TEXTURE, RenderLayer};
use blockscope_scene::BlockStateKey;
use std::fs::{self, File};
use std::io::BufWriter;

#[test]
fn hanging_chain_uses_the_same_texels_from_both_sides() {
    let mut state = BlockStateKey::simple("minecraft:oak_hanging_sign");
    state.properties.insert("attached".into(), "true".into());
    let model = blockscope_mesh::SignGeometry::from_state(&state)
        .unwrap()
        .hanging_model(0);
    let mut chain = model
        .quads
        .iter()
        .filter(|q| q.vertices.iter().all(|p| p[2] == 8.0));
    let front = chain.next().unwrap();
    let back = chain.next().unwrap();
    for (p, uv) in front.vertices.iter().zip(front.uv) {
        let i = back.vertices.iter().position(|v| v == p).unwrap();
        assert_eq!(back.uv[i], uv);
    }
}

#[test]
fn transparent_hanging_sign_chains_use_cutout() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir
        .path()
        .join("assets/minecraft/textures/entity/signs/hanging/oak.png");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut encoder = png::Encoder::new(BufWriter::new(File::create(path).unwrap()), 64, 32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    let mut pixels = [100, 80, 40, 255].repeat(64 * 32);
    pixels[(8 * 64 + 20) * 4 + 3] = 0;
    writer.write_image_data(&pixels).unwrap();
    writer.finish().unwrap();

    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let materials = MaterialSet::open(source).unwrap();
    let mut state = BlockStateKey::simple("minecraft:oak_hanging_sign");
    state.properties.insert("attached".into(), "true".into());
    let block = materials.resolve(&state);
    let chain = block
        .model
        .quads
        .iter()
        .find(|q| q.vertices.iter().all(|p| p[2] == 8.0) && q.normal[2] > 0.99)
        .unwrap();
    assert_eq!(chain.layer.unwrap_or(block.layer), RenderLayer::Cutout);
}

#[test]
fn legacy_sign_uses_its_entity_atlas_with_the_front_uv_upright() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir
        .path()
        .join("assets/minecraft/textures/entity/signs/oak.png");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut encoder = png::Encoder::new(BufWriter::new(File::create(path).unwrap()), 64, 32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer
        .write_image_data(&[100, 80, 40, 255].repeat(64 * 32))
        .unwrap();
    writer.finish().unwrap();
    let mut source = AssetSource::new();
    source.add_dir(dir.path()).unwrap();
    let materials = MaterialSet::open(source).unwrap();
    let resolved = materials.resolve(&BlockStateKey::simple("minecraft:oak_sign"));
    assert_eq!(resolved.model.quads.len(), 12);
    assert!(resolved.model.quads.iter().all(|q| q.texture != NO_TEXTURE));
    let front = resolved
        .model
        .quads
        .iter()
        .find(|q| q.normal[2] > 0.99 && q.vertices.iter().any(|p| p[1] > 17.0))
        .unwrap();
    for (p, uv) in front.vertices.iter().zip(front.uv) {
        let expected_v = if p[1] > 17.0 { 2.0 / 32.0 } else { 14.0 / 32.0 };
        assert!((uv[1] - expected_v).abs() < 0.0001, "{p:?} {uv:?}");
        assert!((uv[0] - 2.0 / 64.0).abs() < 0.0001 || (uv[0] - 26.0 / 64.0).abs() < 0.0001);
    }
}
