// Repository automation. Run through the `cargo xtask` alias.

mod args;
mod entity_gallery;
mod entity_sync;
mod entity_visual;
mod error;
mod fixture_audit;
mod model_audit;
mod msi;
mod process;
mod registry;
mod tasks;
mod version_check;
mod worker;

use std::env;

use args::Args;
use error::{Error, Result};

const USAGE: &str = "\
usage: cargo xtask <command> [options]

commands:
  check                     format check, clippy, and workspace tests
  check-linux               clippy against the Linux triple
  build-static              release CLI build with the static C runtime
  golden-update             regenerate golden manifests and PNGs
  entity-coverage           report entity registry coverage
                            [--require-complete] fail on unreviewed entries
  entity-sync               discover JAR entities/layers and generate model candidates
                            [--jar <client.jar>] [--libraries <dir>] [--version <label>]
                            [--output <empty-dir>] [--cache <dir>] [--python <executable>]
                            [--require-complete]
  entity-gallery            render isolated catalog witnesses for human review
                            --bin <blockscope> --jar <client.jar> --data-version N
                            --output <empty-dir> [--size N] [--id <minecraft:id>]
                            [--witnesses <json>]
  entity-version-check      verify every family used by a release is accounted for
                            [--version <label>] [--require-complete]
  entity-fixture-audit      audit real litematic NBT against the catalog
                            --litematic <file> [--json] [--force-limits]
                            [--data-version N] [--jar <client.jar>]
  entity-visual-report      render the private entity corpus and write HTML/JSON evidence
                            --bin <blockscope> [--fixtures <dir>] [--jars <dir>]
                            [--output <empty-dir>] [--size N] [--cases <json>]
                            [--baseline <previous-report-dir>]
  item-coverage             report item model coverage from a client jar
                            --jar <file> --version <label>
                            [--require-complete] fail on any gap
  entity-model-dump         dump a vanilla model layer as JSON (local only)
                            --jar <file> --class <name> --libraries <dir>
                            [--method <name>] [--width N] [--height N]
                            [--deformation F]
  entity-model-layer        dump a baked ModelLayers entry as JSON (local only)
                            --jar <file> --layer <FIELD> --libraries <dir>
  entity-model-baby         dump baby group paths and scale parameters (local only)
                            --jar <file> --class <name> --layer <FIELD> --libraries <dir>
  entity-model-audit        compare built-in families with baked layers
                            --jar <file> --libraries <dir> [--family <id>]
                            [--layers <FIELD[:slot[:inflate]],...>]
                            [--version <label>]
  entity-version-audit      audit every layer-backed family in the version matrix
                            --jar <file> --libraries <dir> [--version <label>]
                            [--family <id>]
  test-real <kind>          ignored tests against local fixtures
                            kind: litematic | jar
                            --path <file>  fixture directory or client jar
                            -- <args>      forwarded to cargo test
  worker                    build the Cloudflare Worker and pack its output
  pack-worker               repack an existing worker build
  docker-smoke [--tag <t>]  capacity and shutdown check inside the image
  verify-tag <tag>          check a release tag against Cargo.toml
  build-msi                 build the per-user MSI (Windows only)
                            --output <path> [--bin-dir <dir>] [--version <v>]
  test-msi                  install/uninstall lifecycle check (Windows only)
                            [--msi <path>] [--log-dir <dir>]
  release-msi               build, checksum, and upload the MSI (Windows only)
                            --tag <tag> [--triple <triple>]";

fn main() {
    let Err(error) = run() else { return };
    if let Error::Message(message) = &error {
        eprintln!("{message}");
    }
    std::process::exit(error.exit_code());
}

fn run() -> Result<()> {
    let mut argv: Vec<String> = env::args().skip(1).collect();
    if argv.is_empty() {
        return Err(Error::message(USAGE));
    }

    let command = argv.remove(0);
    let args = Args::parse(argv)?;
    if let Some(allowed) = allowed_options(&command) {
        args.ensure_known(allowed)?;
    }

    match command.as_str() {
        "check" => tasks::check(),
        "check-linux" => tasks::check_linux(),
        "build-static" => tasks::build_static(),
        "golden-update" => tasks::golden_update(),
        "entity-coverage" => tasks::entity_coverage(args.flag("require-complete")),
        "entity-version-check" => version_check::check(
            args.option("version").unwrap_or("1.20.1"),
            args.flag("require-complete"),
        ),
        "entity-fixture-audit" => fixture_audit::audit(
            args.require_option("litematic")?,
            args.flag("json"),
            args.flag("force-limits"),
            args.option("data-version")
                .and_then(|value| value.parse().ok()),
            args.option("jar"),
        ),
        "entity-visual-report" => entity_visual::run(&args),
        "entity-sync" => entity_sync::run(&args),
        "entity-gallery" => entity_gallery::run(&args),
        "item-coverage" => tasks::item_coverage(
            args.require_option("jar")?,
            args.option("version"),
            args.flag("require-complete"),
        ),
        "entity-model-dump" => model_audit::dump(
            args.require_option("jar")?,
            args.require_option("class")?,
            args.option("method").unwrap_or("createBodyLayer"),
            args.option("width")
                .and_then(|value| value.parse().ok())
                .unwrap_or(64),
            args.option("height")
                .and_then(|value| value.parse().ok())
                .unwrap_or(64),
            args.option("deformation")
                .and_then(|value| value.parse().ok())
                .unwrap_or(0.0),
            args.option("libraries"),
        ),
        "entity-model-layer" => model_audit::dump_layer(
            args.require_option("jar")?,
            args.require_option("layer")?,
            args.option("libraries"),
        ),
        "entity-model-baby" => model_audit::dump_baby(
            args.require_option("jar")?,
            args.require_option("class")?,
            args.require_option("layer")?,
            args.option("libraries"),
        ),
        "entity-model-audit" => model_audit::audit(
            args.require_option("jar")?,
            args.option("libraries"),
            args.option("family"),
            args.option("layers"),
            args.option("version"),
        ),
        "entity-version-audit" => model_audit::audit_matrix(
            args.require_option("jar")?,
            args.option("libraries"),
            args.option("version").unwrap_or("1.20.1"),
            args.option("family"),
        ),
        "test-real" => {
            let kind = args.require_positional(
                0,
                "usage: cargo xtask test-real <litematic|jar> [--path <file>] [-- <args>]",
            )?;
            tasks::test_real(kind, args.option("path"), &args.rest)
        }
        "docker-smoke" => tasks::docker_smoke(args.option("tag").unwrap_or("blockscope:local")),
        "verify-tag" => {
            let tag = args
                .positional(0)
                .or_else(|| args.option("tag"))
                .ok_or_else(|| Error::message("usage: cargo xtask verify-tag <tag>"))?;
            tasks::verify_tag(tag)
        }
        "worker" => worker::build(),
        "pack-worker" => worker::pack(),
        "build-msi" => msi::build(
            args.require_option("output")?,
            args.option("bin-dir").unwrap_or("target/release"),
            args.option("version"),
        ),
        "test-msi" => msi::test(args.option("msi"), args.option("log-dir")),
        "release-msi" => msi::release(
            args.require_option("tag")?,
            args.option("triple").unwrap_or("x86_64-pc-windows-msvc"),
        ),
        "help" | "--help" | "-h" => {
            println!("{USAGE}");
            Ok(())
        }
        other => Err(Error::message(format!(
            "unknown command: {other}\n\n{USAGE}"
        ))),
    }
}

/// Options each command understands. Anything else is rejected so a misspelled
/// flag cannot silently turn a gate into a no-op.
fn allowed_options(command: &str) -> Option<&'static [&'static str]> {
    Some(match command {
        "check" | "check-linux" | "build-static" | "golden-update" | "worker" | "pack-worker" => {
            &[]
        }
        "entity-coverage" => &["require-complete"],
        "entity-gallery" => &[
            "bin",
            "jar",
            "data-version",
            "output",
            "size",
            "id",
            "python",
            "witnesses",
            "cases",
            "views",
        ],
        "entity-sync" => &[
            "jar",
            "libraries",
            "version",
            "output",
            "cache",
            "python",
            "require-complete",
            "offline",
            "profile",
            "validate-only",
        ],
        "entity-version-check" => &["version", "require-complete"],
        "entity-fixture-audit" => &["litematic", "json", "force-limits", "data-version", "jar"],
        "entity-visual-report" => &[
            "bin", "fixtures", "jars", "output", "size", "cases", "baseline",
        ],
        "item-coverage" => &["jar", "version", "require-complete"],
        "entity-model-dump" => &[
            "jar",
            "class",
            "method",
            "width",
            "height",
            "deformation",
            "libraries",
        ],
        "entity-model-layer" | "entity-model-baby" => &["jar", "layer", "libraries"],
        "entity-model-audit" => &["jar", "libraries", "family", "layers", "version"],
        "entity-version-audit" => &["jar", "libraries", "version", "family"],
        "test-real" => &["path"],
        "docker-smoke" => &["tag"],
        "verify-tag" => &["tag"],
        "build-msi" => &["output", "bin-dir", "version"],
        "test-msi" => &["msi", "log-dir"],
        "release-msi" => &["tag", "triple"],
        "help" | "--help" | "-h" => &[],
        _ => return None,
    })
}
