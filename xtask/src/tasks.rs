// Commands that wrap cargo and docker for local development and CI.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::error::{Error, Result};
use crate::process::{cargo, has_command, output, run, workspace_version};

const LINUX_TARGET: &str = "x86_64-unknown-linux-gnu";

pub fn check() -> Result<()> {
    run(cargo().args(["fmt", "--all", "--check"]))?;
    run(cargo().args([
        "clippy",
        "--workspace",
        "--all-targets",
        "--",
        "-D",
        "warnings",
    ]))?;
    crate::version_check::check("1.20.1", false)?;
    run(cargo().args(["test", "--workspace"]))
}

pub fn check_linux() -> Result<()> {
    if !has_command("rustup") {
        eprintln!("rustup not found; skipping the {LINUX_TARGET} clippy check");
        return Ok(());
    }

    let installed = output(Command::new("rustup").args(["target", "list", "--installed"]))?;
    let installed = String::from_utf8_lossy(&installed.stdout);
    if !installed.lines().any(|line| line.trim() == LINUX_TARGET) {
        run(Command::new("rustup").args(["target", "add", LINUX_TARGET]))?;
    }

    run(cargo().args([
        "clippy",
        "--workspace",
        "--all-targets",
        "--target",
        LINUX_TARGET,
        "--",
        "-D",
        "warnings",
    ]))
}

pub fn build_static() -> Result<()> {
    run(cargo()
        .args([
            "build",
            "--release",
            "--locked",
            "-p",
            "blockscope-cli",
            "--bin",
            "blockscope",
            "--features",
            "gpu",
        ])
        .env("RUSTFLAGS", "-C target-feature=+crt-static"))
}

pub fn golden_update() -> Result<()> {
    run(cargo()
        .args(["test", "-p", "blockscope-cli", "--test", "golden"])
        .env("UPDATE_GOLDEN", "1"))?;
    run(cargo()
        .args(["test", "-p", "blockscope-render", "--test", "golden_png"])
        .env("UPDATE_GOLDEN", "1"))
}

pub fn test_real(kind: &str, path: Option<&str>, extra: &[String]) -> Result<()> {
    let (env_var, tests): (&str, &[(&str, &str)]) = match kind {
        "litematic" => (
            "LITEMATIC_FIXTURES_DIR",
            &[("blockscope-core", "real_files")],
        ),
        "jar" => (
            "MINECRAFT_CLIENT_JAR",
            &[
                ("blockscope-material", "real_jar"),
                ("blockscope-render", "real_materials"),
            ],
        ),
        other => return Err(Error::message(format!("Unknown real test type: {other}"))),
    };

    for (package, test) in tests {
        let mut command = cargo();
        command
            .args(["test", "-p", package, "--test", test, "--", "--ignored"])
            .args(extra);
        if let Some(path) = path.filter(|value| !value.is_empty()) {
            command.env(env_var, path);
        }
        run(&mut command)?;
    }

    Ok(())
}

pub fn docker_smoke(tag: &str) -> Result<()> {
    let limits = ["--cpus=1", "--memory=1g"];

    run(Command::new("docker")
        .args(["run", "--rm"])
        .args(limits)
        .args([tag, "capacity", "--json"]))?;

    // The daemon exits once stdin closes, so send the shutdown request and wait
    // for a clean exit.
    let mut child = Command::new("docker")
        .args(["run", "--rm", "-i"])
        .args(limits)
        .args([tag, "serve"])
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|error| Error::message(format!("docker: {error}")))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(b"{\"type\":\"shutdown\"}\n")?;
    }

    let status = child
        .wait()
        .map_err(|error| Error::message(format!("docker: {error}")))?;
    if status.success() {
        Ok(())
    } else {
        Err(Error::Status(status))
    }
}

pub fn entity_coverage(require_complete: bool) -> Result<()> {
    let catalog = blockscope_entity::EntityCatalog::builtin()
        .map_err(|error| Error::message(error.to_string()))?;
    let report = catalog.coverage();

    println!("entities: {}", report.entity_count);
    println!("variants: {}", report.variant_count);
    println!("families: {}", report.family_count);
    println!(
        "reviewed: {} entities, {} variants, {} families",
        report.reviewed_entities, report.reviewed_variants, report.reviewed_families
    );
    println!("special handlers: {}", report.special_handlers.len());
    println!("missing handlers: {}", report.missing_handlers.len());

    for handler in &report.missing_handlers {
        println!("  handler {handler}");
    }
    for gap in &report.unreviewed {
        match &gap.variant_id {
            Some(variant) => println!(
                "  unreviewed {}/{} ({}, {})",
                gap.entity_id, variant, gap.kind, gap.source_version
            ),
            None => println!(
                "  unreviewed {} ({}, {})",
                gap.entity_id, gap.kind, gap.source_version
            ),
        }
    }

    if require_complete && !report.is_complete() {
        return Err(Error::message(
            "entity catalog is incomplete; see the gaps above",
        ));
    }

    Ok(())
}

pub fn item_coverage(jar: &str, version: Option<&str>, require_complete: bool) -> Result<()> {
    #[derive(serde::Deserialize)]
    struct ClientVersion {
        world_version: i32,
    }

    let version = version.ok_or_else(|| {
        Error::message(
            "usage: cargo xtask item-coverage --jar <client.jar> --version <label> [--require-complete]",
        )
    })?;
    let catalog = blockscope_entity::EntityCatalog::builtin()
        .map_err(|error| Error::message(error.to_string()))?;
    let data_version = catalog
        .versions()
        .iter()
        .find(|(label, _)| label == version)
        .map(|(_, data_version)| *data_version)
        .ok_or_else(|| {
            Error::message(format!(
                "unknown Minecraft version '{version}'; use a label from crates/entity/data/versions.json"
            ))
        })?;

    let mut source = blockscope_material::AssetSource::new();
    source
        .add_jar(Path::new(jar))
        .map_err(|error| Error::message(error.to_string()))?;
    if let Some(bytes) = source
        .read("version.json")
        .map_err(|error| Error::message(error.to_string()))?
    {
        let client: ClientVersion = serde_json::from_slice(&bytes)
            .map_err(|error| Error::message(format!("invalid {jar} version.json: {error}")))?;
        if client.world_version != data_version {
            return Err(Error::message(format!(
                "{jar} has dataVersion {}, but --version {version} requires {data_version}",
                client.world_version
            )));
        }
        let registry = crate::process::root()
            .join("fixtures/private/registry")
            .join(version);
        if registry.try_exists()? {
            source
                .add_dir(&registry)
                .map_err(|error| Error::message(error.to_string()))?;
        }
    }
    write_item_coverage(
        source,
        data_version,
        require_complete,
        std::io::stdout().lock(),
    )
}

fn write_item_coverage(
    source: blockscope_material::AssetSource,
    data_version: i32,
    require_complete: bool,
    mut output: impl Write,
) -> Result<()> {
    use blockscope_item::ItemCoverageDenominator;

    let handlers = blockscope_item::SpecialItemHandlers::default();
    let scan_source = source
        .fork()
        .map_err(|error| Error::message(error.to_string()))?;
    let (report, denominator) =
        blockscope_item::scan_coverage_with_denominator(scan_source, data_version, handlers)
            .map_err(|error| Error::message(error.to_string()))?;

    writeln!(output, "items: {}", report.total)?;
    writeln!(
        output,
        "denominator: {}",
        match denominator {
            ItemCoverageDenominator::Registry => "same-version item registry",
            ItemCoverageDenominator::ModernDefinitions => {
                "item definitions (no same-version registry; registered coverage unverified)"
            }
            ItemCoverageDenominator::LegacyModels => {
                "legacy model heuristic (no same-version registry; registered coverage unverified)"
            }
        }
    )?;
    writeln!(
        output,
        "generated: {}, cuboid: {}, composite: {}, special: {}, empty: {}, missing: {}",
        report.generated,
        report.cuboid,
        report.composite,
        report.special,
        report.empty,
        report.missing
    )?;
    writeln!(
        output,
        "unsupported: definitions {}, namespaces {}, properties {}, tints {}",
        report.unsupported_definitions,
        report.unsupported_namespaces,
        report.unsupported_properties,
        report.unsupported_tints
    )?;
    writeln!(
        output,
        "missing textures: {}, missing special handlers: {}",
        report.missing_textures, report.missing_special_handlers
    )?;
    for path in &report.missing_texture_paths {
        writeln!(output, "  texture {path}")?;
    }
    for entry in &report.entries {
        if entry.kind == "missing" || entry.missing_handler || entry.missing_texture {
            writeln!(
                output,
                "  {} ({}{}{})",
                entry.id,
                entry.kind,
                entry
                    .special
                    .as_deref()
                    .map(|kind| format!(", {kind}"))
                    .unwrap_or_default(),
                if entry.missing_texture {
                    ", missing texture"
                } else {
                    ""
                }
            )?;
        }
    }
    if !report.special_model_issues.is_empty() {
        write_special_model_issues(&mut output, source, data_version, &report)?;
    }

    if require_complete && !report.is_complete() {
        return Err(Error::message(
            "item model coverage is incomplete; see the gaps above",
        ));
    }
    if require_complete && denominator != ItemCoverageDenominator::Registry {
        return Err(Error::message(
            "complete coverage requires a same-version item registry",
        ));
    }
    Ok(())
}

fn write_special_model_issues(
    output: &mut impl Write,
    source: blockscope_material::AssetSource,
    data_version: i32,
    report: &blockscope_item::ItemCoverage,
) -> Result<()> {
    use blockscope_item::{ItemRenderer, ItemStack};
    use blockscope_nbt::{NbtCompound, NbtValue};

    let total = report.special_model_issues.len();
    writeln!(output, "special model issues: {total}")?;
    // The coverage API only exposes aggregate issues. Prepare the same default
    // stacks again on this path to attribute each issue to its item.
    let mut renderer =
        ItemRenderer::open(source).map_err(|error| Error::message(error.to_string()))?;
    let mut seen = 0;
    for entry in &report.entries {
        let mut tag = NbtCompound::default();
        tag.insert("id".to_string(), NbtValue::String(entry.id.clone()));
        let stack = ItemStack::from_compound(&tag).expect("coverage entry is a valid item");
        renderer.prepare(&stack, data_version);
        let diagnostics = renderer.diagnostics();
        for issue in &diagnostics.special_model_issues[seen..] {
            let (branch, reason) = special_model_issue_summary(issue);
            writeln!(
                output,
                "  {} ({branch}): {reason}",
                entry.id.escape_default()
            )?;
        }
        seen = diagnostics.special_model_issues.len();
    }
    if seen != total {
        writeln!(
            output,
            "  attributed {seen} issues on repeat; expected {total}"
        )?;
    }
    Ok(())
}

fn special_model_issue_summary(issue: &str) -> (&str, &'static str) {
    // Report only known branch labels and static reasons: a renderer error may
    // interpolate a value from a model definition or an item component.
    if issue.starts_with("player_head profile") {
        return (
            "player_head",
            "skin unavailable offline; used a vanilla default",
        );
    }
    let (branch, detail) = issue.split_once(": ").unwrap_or(("", ""));
    if !blockscope_item::is_known_special_kind(branch) {
        return ("unknown renderer", "could not prepare special model");
    }
    let reason = match branch {
        _ if detail.starts_with("renderer is unavailable in data version ") => {
            "renderer unavailable in this data version"
        }
        "bundle/selected_item" => "selection is transient GUI state and is not stored in saves",
        "end_cube" => "requires the vanilla end portal shader, which item geometry cannot express",
        "chest" if detail.starts_with("chest_type: invalid chest half ") => {
            "invalid chest half in model definition"
        }
        _ => "could not prepare special model",
    };
    (branch, reason)
}

#[cfg(test)]
#[path = "item_coverage_tests.rs"]
mod item_coverage_tests;

pub fn verify_tag(tag: &str) -> Result<()> {
    let version = workspace_version()?;
    if tag.trim_start_matches('v') != version {
        return Err(Error::message(format!(
            "Tag {tag} does not match workspace version {version}"
        )));
    }

    println!("Tag {tag} matches workspace version {version}");
    Ok(())
}
