mod support;

use std::env;
use std::fs;
use std::process::Output;
use support::*;

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "all-entity command failed ({}):\nstdout: {}\nstderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

#[test]
#[ignore = "requires BLOCKSCOPE_ALL_ENTITIES_LITEMATIC and MINECRAFT_CLIENT_JAR"]
fn real_1_20_1_all_entity_fixture_renders_and_builds_full_geometry() {
    let fixture = env::var_os("BLOCKSCOPE_ALL_ENTITIES_LITEMATIC")
        .expect("BLOCKSCOPE_ALL_ENTITIES_LITEMATIC must point to the 1.20.1 all-entity fixture");
    let jar = env::var_os("MINECRAFT_CLIENT_JAR")
        .expect("MINECRAFT_CLIENT_JAR must point to a client jar");

    let inspect = run(&[
        "inspect",
        fixture.to_str().unwrap(),
        "--force-limits",
        "--compact",
    ]);
    assert_success(&inspect);
    let manifest: serde_json::Value =
        serde_json::from_slice(&inspect.stdout).expect("inspect --compact must emit JSON");
    assert_eq!(manifest["statistics"]["entities"].as_u64(), Some(198_556));
    assert_eq!(manifest["regions"].as_array().unwrap().len(), 124);

    let outputs = tempfile::tempdir().unwrap();
    let output_path = outputs.path().join("all-entities.png");
    let render = run(&[
        "render",
        fixture.to_str().unwrap(),
        "--force-limits",
        "--client-jar",
        jar.to_str().unwrap(),
        "--output",
        output_path.to_str().unwrap(),
        "--width",
        "1024",
        "--height",
        "1024",
        "--supersample",
        "1",
        "--backend",
        "cpu",
        "--lighting",
        "flat-v1",
        "--json",
    ]);
    assert_success(&render);

    let stats: serde_json::Value =
        serde_json::from_slice(&render.stdout).expect("render --json must emit JSON");
    assert!(
        stats["triangles"].as_u64().unwrap() > 13_000_000,
        "expected the full 124-region mesh, got {} triangles",
        stats["triangles"]
    );
    assert!(stats["pixelsWritten"].as_u64().unwrap() > 100_000);
    assert!(fs::metadata(&output_path).unwrap().len() > 200_000);
}
