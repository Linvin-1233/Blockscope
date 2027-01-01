use blockscope_core::LitematicError;
use blockscope_mesh::{MeshBuildOptions, MeshError};
use blockscope_render::RenderError;
use blockscope_scene::{Manifest, SceneError, sha256};
use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand};
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::ui::{ACCENT, BOLD, MUTED};

#[cfg(windows)]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod capacity;
mod commands;
mod file_io;
mod runtime;
mod serve;
mod still_png;
mod supervise;
mod ui;
mod video;
mod view_angles;

pub(crate) use file_io::read_file_limited;
pub(crate) use runtime::*;

/// Litematic parser and render service.
#[derive(Debug, Parser)]
#[command(
    name = "blockscope",
    version,
    about = "Blockscope - headless Litematic image renderer",
    override_usage = "blockscope [OPTIONS] <FILE>\n       blockscope <COMMAND>",
    after_help = "Example: blockscope house.litematic --size 4k -o view.png\nUse --help for all options and commands.",
    after_long_help = "\
Examples:
  blockscope model.litematic
  blockscope model.litematic --jar client.jar --size 4k -o out.png
  blockscope model.litematic --terminal --no-file
  blockscope inspect model.litematic --json
  blockscope serve

Color: --color auto|always|never. NO_COLOR is honored in auto mode.
Run `blockscope help <command>` for command-specific help."
)]
struct Cli {
    /// When to use color in output: auto, always, or never.
    #[arg(long, global = true, value_name = "WHEN", default_value = "auto")]
    color: ui::ColorMode,
    #[command(flatten)]
    image: commands::render::RenderArgs,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Inspect a litematic and print its manifest.
    Inspect(InspectArgs),
    /// Validate a litematic without printing the full manifest.
    Validate(ValidateArgs),
    /// Print material statistics.
    Stats(StatsArgs),
    /// Build a color-block mesh and optionally export it.
    Mesh(commands::mesh::MeshArgs),
    /// Render a color-block mesh to PNG or directly to terminal graphics.
    #[command(hide = true, alias = "term")]
    Preview(commands::render::RenderArgs),
    /// Measure parse, mesh, render, and PNG timings.
    Bench(commands::bench::BenchArgs),
    /// Render a keyframed camera animation to MP4 or GIF.
    Animate(commands::animate::AnimateArgs),
    /// Report model and texture coverage from a resource pack.
    Materials(commands::materials::MaterialsArgs),
    /// Print detected CPU and memory capacity with suggested pool settings.
    Capacity(commands::capacity::CapacityArgs),
    /// Run as a long-lived worker speaking newline-delimited JSON on stdio.
    Serve(serve::ServeArgs),
    #[command(hide = true)]
    SupervisedWorker(serve::ServeArgs),
    /// Spawn and route jobs across a pool of worker processes.
    Supervise(supervise::SuperviseArgs),
}

#[derive(Debug, Args, Clone, Copy, Default)]
pub(crate) struct MeshOptionArgs {
    /// Merge coplanar faces with identical material and lighting into larger
    /// quads. Accepted but ignored by render and bench to preserve pixels.
    #[arg(long)]
    greedy_mesh: bool,
    /// Round fractional fluid and plant vertices to a 1/1440 block grid. Lower
    /// mesh memory, but a small number of edge pixels can move.
    #[arg(long)]
    quantize_mesh: bool,
}

impl MeshOptionArgs {
    pub(crate) const fn still_options(self) -> MeshBuildOptions {
        // Merging changes triangle coverage and bypasses visibility filtering.
        MeshBuildOptions {
            greedy: false,
            ..self.options()
        }
    }

    pub(crate) const fn options(self) -> MeshBuildOptions {
        MeshBuildOptions {
            greedy: self.greedy_mesh,
            quantize_positions: self.quantize_mesh,
            structured: false,
        }
    }
}

#[derive(Debug, Args, Clone, Copy, Default)]
pub(crate) struct EntityContentArgs {
    /// Omit ordinary entities and their attachments.
    #[arg(long)]
    no_entities: bool,
    /// Omit NBT-dependent block-entity details, retaining base block models.
    #[arg(long)]
    no_block_entity_details: bool,
}

impl EntityContentArgs {
    pub(crate) const fn options(self) -> blockscope_entity_mesh::EntityContentOptions {
        blockscope_entity_mesh::EntityContentOptions {
            include_entities: !self.no_entities,
            include_block_entity_details: !self.no_block_entity_details,
        }
    }
}

#[derive(Debug, Args, Clone, Copy, Default)]
pub(crate) struct LimitArgs {
    /// Disable parser, mesh, and render size limits. Can exhaust memory.
    #[arg(long)]
    force_limits: bool,
    /// Skip TileEntities payloads, including visible sign text. Still validates the list.
    #[arg(long)]
    ignore_block_entity_nbt: bool,
}

#[derive(Debug, Args)]
struct InspectArgs {
    file: PathBuf,
    /// Print the full manifest as JSON.
    #[arg(long)]
    json: bool,
    /// Print compact JSON; implies --json.
    #[arg(long)]
    compact: bool,
    #[command(flatten)]
    limits: LimitArgs,
}

#[derive(Debug, Args)]
struct ValidateArgs {
    file: PathBuf,
    #[command(flatten)]
    limits: LimitArgs,
}

#[derive(Debug, Args)]
struct StatsArgs {
    file: PathBuf,
    /// Print statistics as JSON.
    #[arg(long)]
    json: bool,
    #[command(flatten)]
    limits: LimitArgs,
}

#[derive(Debug, Args, Clone, Default)]
struct AssetArgs {
    /// Read blockstates, models, and textures directly from a client jar.
    #[arg(long)]
    client_jar: Option<PathBuf>,
    /// Read assets from an extracted assets/resource-pack directory.
    #[arg(long)]
    assets: Option<PathBuf>,
    /// Optional resource-pack overlay directory or zip.
    #[arg(long)]
    resource_pack: Option<PathBuf>,
    /// Texture filter: nearest or linear.
    #[arg(long, default_value = "nearest")]
    texture_filter: String,
}

impl AssetArgs {
    /// Rebuild the asset flags for a child worker process.
    fn cli_args(&self) -> Vec<std::ffi::OsString> {
        let mut args = Vec::new();
        for (flag, value) in [
            ("--client-jar", &self.client_jar),
            ("--assets", &self.assets),
            ("--resource-pack", &self.resource_pack),
        ] {
            if let Some(path) = value {
                args.push(flag.into());
                args.push(path.as_os_str().to_os_string());
            }
        }
        args.push("--texture-filter".into());
        args.push(self.texture_filter.clone().into());
        args
    }
}

fn main() -> ExitCode {
    let early_color = ui::color_mode_from_args();
    let mut args = std::env::args_os().skip(1);
    let mut short_help = false;
    while let Some(arg) = args.next() {
        if arg == "--color" {
            args.next();
            continue;
        }
        if arg.to_string_lossy().starts_with("--color=") {
            continue;
        }
        short_help = arg == "-h";
        if arg == "render" {
            let file = args
                .next()
                .filter(|s| !s.to_string_lossy().starts_with('-'))
                .unwrap_or_else(|| "<FILE>".into());
            eprintln!(
                "error: 'render' was removed; use blockscope {} [OPTIONS]",
                file.to_string_lossy()
            );
            return ExitCode::from(2);
        }
        break;
    }
    let mut command = Cli::command()
        .mut_arg("resource_pack", |arg| arg.value_name("PATH"))
        .mut_arg("client_jar", |arg| {
            arg.visible_alias("jar")
                .value_name("PATH")
                .help("Client jar or folder (auto-detected)")
        })
        .mut_args(|arg| {
            let common = matches!(
                arg.get_id().as_str(),
                "file"
                    | "output"
                    | "size"
                    | "supersample"
                    | "quiet"
                    | "client_jar"
                    | "resource_pack"
                    | "yaw"
                    | "elevation"
                    | "background"
                    | "backend"
                    | "threads"
                    | "verbose"
            );
            arg.hide_short_help(!common)
        })
        .color(early_color.clap_choice())
        .styles(ui::clap_styles());
    if short_help {
        command = command.help_template(
            "{about}\n\n{usage-heading} {usage}\n\nOptions:\n{options}{after-help}\n",
        );
    }
    let matches = command.get_matches();
    if (matches.subcommand().is_some() || !matches.contains_id("file"))
        && matches.ids().any(|id| {
            id != "color"
                && matches.value_source(id.as_str()) == Some(clap::parser::ValueSource::CommandLine)
        })
    {
        eprintln!("error: expected blockscope <FILE> [OPTIONS]");
        return ExitCode::from(2);
    }
    let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|error| error.exit());
    ui::init(cli.color);
    let _console = ui::ConsoleGuard::enable_utf8();

    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            ui::errln!("{}error:{:#} {}", ui::ERROR, ui::ERROR, error.message);
            ExitCode::from(error.exit_code)
        }
    }
}

fn run(cli: Cli) -> Result<(), CliError> {
    let Some(command) = cli.command else {
        if cli.image.file.is_some() {
            return commands::render::run(cli.image);
        }
        ui::banner::print();
        return Ok(());
    };

    match command {
        Command::Inspect(args) => inspect(args),
        Command::Validate(args) => validate(args),
        Command::Stats(args) => stats(args),
        Command::Mesh(args) => commands::mesh::run(args),
        Command::Preview(args) => commands::render::run(args),
        Command::Bench(args) => commands::bench::run(args),
        Command::Animate(args) => commands::animate::run(args),
        Command::Materials(args) => commands::materials::run(args),
        Command::Capacity(args) => commands::capacity::run(args),
        Command::Serve(args) => serve::run(args, file_io::MAX_REQUEST_LINE_BYTES),
        // supervise already bounded the client line before adding the hash and PNG stage.
        Command::SupervisedWorker(args) => serve::run(args, usize::MAX),
        Command::Supervise(args) => supervise::run(args),
    }
}

fn inspect(args: InspectArgs) -> Result<(), CliError> {
    warn_forced(args.limits.force_limits);
    let (input, scene) = load_recorded_scene(
        &args.file,
        args.limits.force_limits,
        args.limits.ignore_block_entity_nbt,
    )?;
    let manifest = Manifest::from_scene(&scene, sha256(&input), env!("CARGO_PKG_VERSION"));

    if args.json || args.compact {
        let json = if args.compact {
            manifest.to_json()
        } else {
            manifest.to_json_pretty()
        }
        .map_err(CliError::internal)?;
        println!("{json}");
    } else {
        print_summary(&args.file, &manifest);
    }

    Ok(())
}

fn validate(args: ValidateArgs) -> Result<(), CliError> {
    warn_forced(args.limits.force_limits);
    let (_, scene) = load_recorded_scene(
        &args.file,
        args.limits.force_limits,
        args.limits.ignore_block_entity_nbt,
    )?;

    ui::outln!(
        "{}OK:{:#} {}",
        ui::SUCCESS,
        ui::SUCCESS,
        args.file.display()
    );
    ui::outln!(
        "  {MUTED}litematic:{MUTED:#} v{} {MUTED}(data {}){MUTED:#}",
        scene.metadata.litematic_version,
        scene.metadata.minecraft_data_version
    );
    ui::outln!("  {MUTED}regions:{MUTED:#} {}", scene.regions.len());
    ui::outln!("  {MUTED}bounds:{MUTED:#} {:?}", scene.bounds.size());
    ui::outln!(
        "  {MUTED}volume:{MUTED:#} {} {MUTED}(air {}, non-air {}){MUTED:#}",
        scene.statistics.volume,
        scene.statistics.air,
        scene.statistics.non_air
    );

    if !scene.diagnostics.is_empty() {
        ui::outln!("  {MUTED}diagnostics:{MUTED:#} {}", scene.diagnostics.len());
        for diagnostic in &scene.diagnostics {
            let style = match diagnostic.severity.as_str() {
                "error" => ui::ERROR,
                "warning" => ui::WARNING,
                _ => ui::MUTED,
            };
            ui::outln!(
                "    {style}{}{style:#} [{style}{}{style:#}] {}",
                diagnostic.severity.as_str(),
                diagnostic.code.as_str(),
                diagnostic.message
            );
        }
    }

    Ok(())
}

fn stats(args: StatsArgs) -> Result<(), CliError> {
    warn_forced(args.limits.force_limits);
    let (input, scene) = load_recorded_scene(
        &args.file,
        args.limits.force_limits,
        args.limits.ignore_block_entity_nbt,
    )?;

    if args.json {
        let manifest = Manifest::from_scene(&scene, sha256(&input), env!("CARGO_PKG_VERSION"));
        let json =
            serde_json::to_string_pretty(&manifest.statistics).map_err(CliError::internal)?;
        println!("{json}");
        return Ok(());
    }

    let statistics = &scene.statistics;
    ui::outln!("{MUTED}volume:{MUTED:#} {}", statistics.volume);
    ui::outln!("{MUTED}air:{MUTED:#} {}", statistics.air);
    ui::outln!("{MUTED}non-air:{MUTED:#} {}", statistics.non_air);
    ui::outln!(
        "{MUTED}block entities:{MUTED:#} {}",
        statistics.block_entities
    );
    ui::outln!("{MUTED}entities:{MUTED:#} {}", statistics.entities);
    ui::outln!("{MUTED}blocks:{MUTED:#}");

    let mut blocks: Vec<_> = statistics.blocks.iter().collect();
    blocks.sort_by(|left, right| {
        right
            .1
            .cmp(left.1)
            .then_with(|| left.0.canonical().cmp(&right.0.canonical()))
    });

    ui::outln!("{MUTED}{:>10}  BLOCK STATE{MUTED:#}", "COUNT");
    for (state, count) in blocks {
        if state.is_air() {
            continue;
        }
        ui::outln!("{MUTED}{count:>10}{MUTED:#}  {}", state.canonical());
    }

    Ok(())
}

fn print_summary(path: &Path, manifest: &Manifest) {
    ui::outln!("{MUTED}file:{MUTED:#} {ACCENT}{}{ACCENT:#}", path.display());
    ui::outln!(
        "{MUTED}litematic:{MUTED:#} v{} {MUTED}(data {}){MUTED:#}",
        manifest.parser.litematic_version,
        manifest.parser.minecraft_data_version
    );

    if let Some(name) = &manifest.metadata.name {
        ui::outln!("{MUTED}name:{MUTED:#} {BOLD}{name}{BOLD:#}");
    }
    if let Some(author) = &manifest.metadata.author {
        ui::outln!("{MUTED}author:{MUTED:#} {author}");
    }

    ui::outln!("{MUTED}regions:{MUTED:#} {}", manifest.regions.len());
    ui::outln!(
        "{MUTED}bounds:{MUTED:#} min {:?}, max {:?}, size {:?}",
        manifest.bounds.min,
        manifest.bounds.max_exclusive,
        manifest.bounds.size
    );
    ui::outln!(
        "{MUTED}volume:{MUTED:#} {} {MUTED}(air {}, non-air {}){MUTED:#}",
        manifest.statistics.volume,
        manifest.statistics.air,
        manifest.statistics.non_air
    );
    ui::outln!(
        "{MUTED}block entities:{MUTED:#} {}",
        manifest.statistics.block_entities
    );
    ui::outln!("{MUTED}entities:{MUTED:#} {}", manifest.statistics.entities);
    ui::outln!(
        "{MUTED}diagnostics:{MUTED:#} {}",
        manifest.diagnostics.len()
    );
    ui::outln!(
        "{MUTED}input hash:{MUTED:#} {MUTED}{}{MUTED:#}",
        manifest.input_hash
    );
    ui::outln!(
        "{MUTED}scene hash:{MUTED:#} {MUTED}{}{MUTED:#}",
        manifest.scene_hash
    );
}

#[derive(Debug)]
struct CliError {
    exit_code: u8,
    message: String,
}

impl CliError {
    fn input(message: impl Into<String>) -> Self {
        Self {
            exit_code: 2,
            message: message.into(),
        }
    }

    fn internal(error: impl fmt::Display) -> Self {
        Self {
            exit_code: 1,
            message: format!("INTERNAL_ERROR: {error}"),
        }
    }

    fn is_backend_unavailable(&self) -> bool {
        self.message.starts_with("BACKEND_UNAVAILABLE")
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl From<LitematicError> for CliError {
    fn from(error: LitematicError) -> Self {
        Self::input(error.to_string())
    }
}

impl From<MeshError> for CliError {
    fn from(error: MeshError) -> Self {
        Self::input(error.to_string())
    }
}

impl From<RenderError> for CliError {
    fn from(error: RenderError) -> Self {
        Self::input(error.to_string())
    }
}

impl From<blockscope_material::MaterialError> for CliError {
    fn from(error: blockscope_material::MaterialError) -> Self {
        Self::input(error.to_string())
    }
}

impl From<SceneError> for CliError {
    fn from(error: SceneError) -> Self {
        Self::input(error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use blockscope_mesh::MeshLimits;
    use blockscope_render::RenderOptions;
    use blockscope_scene::{BlockStateKey, PackedIndices, Region, Scene, SceneMetadata};

    fn one_block_scene() -> Scene {
        let states = PackedIndices::from_values(2, &[0]).unwrap();
        let region = Region {
            name: "main".to_string(),
            origin: [0, 0, 0],
            size: [1, 1, 1],
            data_version: 0,
            palette: vec![BlockStateKey::simple("minecraft:stone")],
            states,
            block_entities: Vec::new(),
            entities: Vec::new(),
            pending_block_tick_count: 0,
            pending_fluid_tick_count: 0,
        };
        Scene::new(SceneMetadata::default(), vec![region], Vec::new()).unwrap()
    }

    #[test]
    fn prepare_scene_rejects_oversized_thread_requests() {
        let error = match prepare_scene(
            one_block_scene(),
            None,
            &MeshLimits::default(),
            blockscope_entity_mesh::ScenePreparationOptions {
                threads: 100_000,
                ..Default::default()
            },
        ) {
            Ok(_) => panic!("oversized thread request must be rejected"),
            Err(error) => error,
        };

        assert!(
            error.message.starts_with("INVALID_RENDER_OPTIONS: threads"),
            "{error}"
        );
    }

    #[test]
    fn forced_limits_raise_every_cap() {
        assert!(mesh_limits(true).max_quads > mesh_limits(false).max_quads);
        assert!(
            decode_limits(true, false).max_input_bytes
                > decode_limits(false, false).max_input_bytes
        );
        assert!(scene_limits(true).max_total_volume > scene_limits(false).max_total_volume);

        let mut options = RenderOptions::default();
        apply_render_limits(true, &mut options);
        assert_eq!(options.max_pixels, u64::MAX);
        assert_eq!(options.max_supersampled_pixels, u64::MAX);
    }
}
