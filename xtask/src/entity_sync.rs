use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::Value;

use crate::args::Args;
use crate::error::{Error, Result};

// Keep launcher/network and archive processing outside the runtime dependency tree.
pub fn run(args: &Args) -> Result<()> {
    if args.option("validate-only").is_some() || args.flag("validate-only") {
        return validate_candidates(Path::new(args.require_option("validate-only")?));
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or_else(|| Error::message("cannot find repository root"))?;
    let python = args
        .option("python")
        .unwrap_or(if cfg!(windows) { "python" } else { "python3" });
    let mut command = Command::new(python);
    command.arg(root.join("xtask/tools/entity_sync.py"));
    for name in ["jar", "libraries", "version", "output", "cache", "profile"] {
        if let Some(value) = args.option(name) {
            command.arg(format!("--{name}")).arg(value);
        }
    }
    if args.flag("offline") {
        command.arg("--offline");
    }
    if args.flag("require-complete") {
        command.arg("--require-complete");
    }
    let status = command
        .status()
        .map_err(|error| Error::message(format!("entity-sync Python: {error}")))?;
    if !status.success() {
        return Err(Error::message("entity-sync failed; see diagnostics above"));
    }
    let default_output = root.join("out/entity-sync");
    let output = args
        .option("output")
        .map(Path::new)
        .unwrap_or(&default_output);
    validate_candidates(output)
}

fn validate_candidates(output: &Path) -> Result<()> {
    let read = |path: &Path| {
        fs::read_to_string(path)
            .map_err(|error| Error::message(format!("{}: {error}", path.display())))
    };
    let versions = read(&output.join("versions.json"))?;
    let entities = read(&output.join("entities.json"))?;
    let report = read(&output.join("report.json"))?;
    let models_dir = output.join("models");
    // A discovery run that produced no family at all writes no models directory;
    // the entity file still has to validate against the real schema.
    let mut paths = if models_dir.is_dir() {
        fs::read_dir(&models_dir)
            .map_err(|error| Error::message(format!("{}: {error}", models_dir.display())))?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|error| Error::message(error.to_string()))?
    } else {
        Vec::new()
    };
    paths.sort();
    let models = paths
        .iter()
        .map(|path| read(path))
        .collect::<Result<Vec<_>>>()?;
    let references = models.iter().map(String::as_str).collect::<Vec<_>>();
    blockscope_entity::EntityCatalog::from_json(&versions, &[&entities], &references)
        .map_err(|error| Error::message(format!("generated candidate catalog: {error}")))?;
    // Candidates are review input. A `reviewed` flag that is not false anywhere in
    // the written output means an unreviewed artifact granted itself approval.
    ensure_unreviewed("report.json", &report)?;
    ensure_unreviewed("entities.json", &entities)?;
    for model in &models {
        ensure_unreviewed("models/*.json", model)?;
    }
    println!("Generated candidates passed EntityCatalog schema validation.");
    Ok(())
}

fn ensure_unreviewed(label: &str, json: &str) -> Result<()> {
    let value: Value =
        serde_json::from_str(json).map_err(|error| Error::message(format!("{label}: {error}")))?;
    match approved_path(&value) {
        Some(path) => Err(Error::message(format!(
            "{label}: generated candidates must keep reviewed=false ({path})"
        ))),
        None => Ok(()),
    }
}

fn approved_path(value: &Value) -> Option<String> {
    match value {
        Value::Object(map) => {
            if map
                .get("reviewed")
                .is_some_and(|reviewed| reviewed != &Value::Bool(false))
            {
                return Some("reviewed".to_string());
            }
            map.iter()
                .find_map(|(key, child)| approved_path(child).map(|inner| format!("{key}.{inner}")))
        }
        Value::Array(items) => items.iter().enumerate().find_map(|(index, child)| {
            approved_path(child).map(|inner| format!("[{index}].{inner}"))
        }),
        _ => None,
    }
}

#[cfg(test)]
#[path = "entity_sync_tests.rs"]
mod tests;
