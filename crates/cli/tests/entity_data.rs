mod support;

use blockscope_scene::{Manifest, ManifestStatistics};
use support::*;

fn entity_fixture() -> Vec<u8> {
    let mut lists = RegionLists::default();
    lists.entities.push(entity(
        "minecraft:armor_stand",
        [0.5, 0.0, 0.5],
        [90.0, 0.0],
    ));
    lists.entities.push(compound_payload(&[]));
    let region = region_with_palette_and_lists(
        "main",
        [0, 0, 0],
        [1, 1, 1],
        None,
        &[palette_entry("minecraft:air")],
        &[0],
        &lists,
    );
    litematic(
        7,
        None,
        3700,
        &metadata("entities", [1, 1, 1], 1, 1, 0),
        &[region],
    )
}

#[test]
fn inspect_reports_entity_counts_and_diagnostics() {
    let file = write_fixture(&entity_fixture());
    let path = file.path().to_str().unwrap();
    let output = run(&["inspect", path, "--json"]);

    assert!(output.status.success());
    let manifest: Manifest = serde_json::from_slice(&output.stdout).unwrap();

    assert_eq!(manifest.regions[0].entities, 1);
    assert_eq!(manifest.statistics.entities, 1);
    assert!(
        manifest
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "INVALID_ENTITY")
    );
}

#[test]
fn stats_reports_entity_counts() {
    let file = write_fixture(&entity_fixture());
    let path = file.path().to_str().unwrap();
    let output = run(&["stats", path, "--json"]);

    assert!(output.status.success());
    let stats: ManifestStatistics = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(stats.entities, 1);
}

#[test]
fn validate_succeeds_with_an_invalid_entity_warning() {
    let file = write_fixture(&entity_fixture());
    let path = file.path().to_str().unwrap();
    let output = run(&["validate", path]);

    assert!(output.status.success());
}
