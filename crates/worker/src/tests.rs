use super::*;
use crate::render::PreparedRender;
use std::io::{Cursor, Write};

mod entity_rendering;

fn render_png(
    prepared: PreparedRender,
    materials: Option<&MaterialSet>,
) -> std::result::Result<Vec<u8>, ApiError> {
    match render_response(prepared, materials)? {
        RenderResponse::Png(bytes) => Ok(bytes),
        RenderResponse::Report(_) => panic!("expected PNG response"),
    }
}

fn named(tag: u8, name: &str, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    out.extend_from_slice(&(name.len() as u16).to_be_bytes());
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(payload);
    out
}

fn root(children: &[u8]) -> Vec<u8> {
    let mut out = vec![10, 0, 0];
    out.extend_from_slice(children);
    out.push(0);
    out
}

fn int(name: &str, value: i32) -> Vec<u8> {
    named(3, name, &value.to_be_bytes())
}

fn string(name: &str, value: &str) -> Vec<u8> {
    let mut payload = (value.len() as u16).to_be_bytes().to_vec();
    payload.extend_from_slice(value.as_bytes());
    named(8, name, &payload)
}

fn compound_payload(children: &[u8]) -> Vec<u8> {
    let mut payload = children.to_vec();
    payload.push(0);
    payload
}

fn compound(name: &str, children: &[u8]) -> Vec<u8> {
    named(10, name, &compound_payload(children))
}

fn list_of_compounds(name: &str, entries: &[Vec<u8>]) -> Vec<u8> {
    let mut payload = vec![10];
    payload.extend_from_slice(&(entries.len() as i32).to_be_bytes());
    for entry in entries {
        payload.extend_from_slice(entry);
    }
    named(9, name, &payload)
}

fn long_array(name: &str, values: &[i64]) -> Vec<u8> {
    let mut payload = (values.len() as i32).to_be_bytes().to_vec();
    for value in values {
        payload.extend_from_slice(&value.to_be_bytes());
    }
    named(12, name, &payload)
}

fn vec3i(name: &str, x: i32, y: i32, z: i32) -> Vec<u8> {
    let mut children = Vec::new();
    children.extend(int("x", x));
    children.extend(int("y", y));
    children.extend(int("z", z));
    compound(name, &children)
}

fn palette_entry(name: &str) -> Vec<u8> {
    compound_payload(&string("Name", name))
}

/// Two stone blocks on a 2x1x1 region; enough geometry to render.
fn tiny_litematic() -> Vec<u8> {
    let mut region = Vec::new();
    region.extend(vec3i("Position", 0, 0, 0));
    region.extend(vec3i("Size", 2, 1, 1));
    region.extend(list_of_compounds(
        "BlockStatePalette",
        &[
            palette_entry("minecraft:air"),
            palette_entry("minecraft:stone"),
        ],
    ));
    // Palette ids use 4-bit cells; 0x11 puts stone in both blocks.
    region.extend(long_array("BlockStates", &[0x11]));

    let mut children = Vec::new();
    children.extend(int("Version", 7));
    children.extend(int("MinecraftDataVersion", 3700));
    children.extend(compound("Metadata", &string("Name", "worker-test")));
    children.extend(compound("Regions", &compound("main", &region)));
    root(&children)
}

fn stone_texture() -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[220, 40, 40, 255]).unwrap();
        writer.finish().unwrap();
    }
    bytes
}

fn stone_pack() -> Vec<u8> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut cursor);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        writer.start_file("pack.mcmeta", options).unwrap();
        writer
            .write_all(br#"{"pack":{"pack_format":15,"description":"worker test"}}"#)
            .unwrap();
        writer
            .start_file("assets/minecraft/blockstates/stone.json", options)
            .unwrap();
        writer
            .write_all(br#"{"variants":{"":{"model":"minecraft:block/stone"}}}"#)
            .unwrap();
        writer
            .start_file("assets/minecraft/models/block/stone.json", options)
            .unwrap();
        writer
            .write_all(
                br##"{
                    "textures":{"all":"block/stone"},
                    "elements":[{
                        "from":[0,0,0],
                        "to":[16,16,16],
                        "faces":{
                            "down":{"texture":"#all","cullface":"down"},
                            "up":{"texture":"#all","cullface":"up"},
                            "north":{"texture":"#all","cullface":"north"},
                            "south":{"texture":"#all","cullface":"south"},
                            "west":{"texture":"#all","cullface":"west"},
                            "east":{"texture":"#all","cullface":"east"}
                        }
                    }]
                }"##,
            )
            .unwrap();
        writer
            .start_file("assets/minecraft/textures/block/stone.png", options)
            .unwrap();
        writer.write_all(&stone_texture()).unwrap();
        writer.finish().unwrap();
    }
    cursor.into_inner()
}

fn query() -> QueryOptions {
    QueryOptions {
        width: Some(64),
        height: Some(64),
        ..QueryOptions::default()
    }
}

#[test]
fn renders_color_only_litematic() {
    let litematic = tiny_litematic();
    let png = render_png(prepare_render(&litematic, &query()).unwrap(), None).unwrap();
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
}

#[test]
fn renders_zipped_pack_litematic() {
    let litematic = tiny_litematic();
    let color = render_png(prepare_render(&litematic, &query()).unwrap(), None).unwrap();

    let materials = materials_from_pack(stone_pack()).unwrap();
    let textured = render_png(
        prepare_render(&litematic, &query()).unwrap(),
        Some(&materials),
    )
    .unwrap();

    assert!(textured.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert_ne!(
        textured, color,
        "the bundled texture must change the render"
    );
}

#[test]
fn caches_materials_by_path() {
    let first = Rc::new(materials_from_pack(stone_pack()).unwrap());
    cache_materials("/test-pack.zip", Rc::clone(&first));

    assert!(Rc::ptr_eq(
        &first,
        &cached_materials("/test-pack.zip").unwrap()
    ));
    assert!(cached_materials("/other-pack.zip").is_none());
}
