// Regression tests for the generated-candidate gate. They exercise the real
// EntityCatalog schema so a normalization change that emits an invalid family,
// a dangling model reference or a self-approved candidate fails the gate.

use std::fs;
use std::path::Path;

use super::validate_candidates;

const VERSIONS: &str = r#"{"schemaVersion":1,"versions":[{"label":"26.2","dataVersion":4903}]}"#;

const MODEL: &str = r#"{"schemaVersion":1,"families":[{"id":"jar_probe_main_00000000",
"textureSize":[64,64],"parts":[{"name":"body","pivot":[0,24,0],"rotation":[0,0,0],
"scale":[1,1,1],"boxes":[{"from":[-4,12,-2],"to":[4,24,2],"uv":[0,0],"inflate":0,
"mirror":false}],"children":[]}],"reviewed":false,"sourceVersion":"26.2"}]}"#;

const ENTITY: &str = r#"{"schemaVersion":1,"entities":[{"id":"minecraft:probe",
"versions":{"min":4903,"max":4903},"category":"misc",
"dimensions":{"width":0.6,"height":1.8},"defaultVariant":"default",
"variants":[{"id":"default","model":{"kind":"parts","family":"jar_probe_main_00000000",
"textures":["entity/probe/probe"]},"reviewed":false,"sourceVersion":"26.2"}]}]}"#;

const REPORT: &str = r#"{"schemaVersion":1,"version":"26.2","dataVersion":4903,
"reviewed":false}"#;

fn write_output(root: &Path, model: Option<&str>, entities: &str, report: &str) {
    fs::write(root.join("versions.json"), VERSIONS).expect("versions");
    fs::write(root.join("entities.json"), entities).expect("entities");
    fs::write(root.join("report.json"), report).expect("report");
    if let Some(model) = model {
        fs::create_dir_all(root.join("models")).expect("models directory");
        fs::write(root.join("models/jar_probe_main_00000000.json"), model).expect("model");
    }
}

#[test]
fn generated_candidates_pass_the_real_catalog_schema() {
    let directory = tempfile::tempdir().expect("temporary directory");
    write_output(directory.path(), Some(MODEL), ENTITY, REPORT);

    validate_candidates(directory.path()).expect("a normalized candidate must validate");
}

#[test]
fn a_candidate_without_its_model_family_is_rejected() {
    let directory = tempfile::tempdir().expect("temporary directory");
    write_output(directory.path(), None, ENTITY, REPORT);

    let error = validate_candidates(directory.path())
        .expect_err("a dangling family reference must not pass the gate");
    assert!(
        error.to_string().contains("generated candidate catalog"),
        "{error}"
    );
}

#[test]
fn an_invalid_generated_model_is_rejected() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let model = MODEL.replace("\"scale\":[1,1,1]", "\"scale\":[0,1,1]");
    write_output(directory.path(), Some(&model), ENTITY, REPORT);

    let error =
        validate_candidates(directory.path()).expect_err("a zero part scale must not validate");
    assert!(error.to_string().contains("scale"), "{error}");

    // A duplicate part name only fails inside the catalog validator, so this also
    // proves the generated families reach the real schema checks.
    let directory = tempfile::tempdir().expect("temporary directory");
    let model = MODEL.replace(
        "\"children\":[]}],",
        "\"children\":[{\"name\":\"body\",\"pivot\":[0,24,0],\"rotation\":[0,0,0],\
\"scale\":[1,1,1],\"boxes\":[],\"children\":[]}]}],",
    );
    write_output(directory.path(), Some(&model), ENTITY, REPORT);

    let error =
        validate_candidates(directory.path()).expect_err("a duplicate part name must not validate");
    assert!(
        error.to_string().contains("duplicate or empty part name"),
        "{error}"
    );
}

#[test]
fn a_generated_candidate_cannot_approve_itself() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let report = REPORT.replace("\"reviewed\":false", "\"reviewed\":true");
    write_output(directory.path(), Some(MODEL), ENTITY, &report);

    let error = validate_candidates(directory.path())
        .expect_err("a self-approved report must not pass the gate");
    assert!(error.to_string().contains("reviewed=false"), "{error}");

    let directory = tempfile::tempdir().expect("temporary directory");
    let entities = ENTITY.replace(
        "\"reviewed\":false,\"sourceVersion\":\"26.2\"",
        "\"reviewed\":true,\"sourceVersion\":\"26.2\"",
    );
    write_output(directory.path(), Some(MODEL), &entities, REPORT);

    let error = validate_candidates(directory.path())
        .expect_err("a self-approved variant must not pass the gate");
    assert!(error.to_string().contains("reviewed=false"), "{error}");
}

#[test]
fn a_run_without_generated_models_still_validates() {
    let directory = tempfile::tempdir().expect("temporary directory");
    write_output(
        directory.path(),
        None,
        r#"{"schemaVersion":1,"entities":[]}"#,
        REPORT,
    );

    validate_candidates(directory.path()).expect("an empty candidate set must validate");
}
