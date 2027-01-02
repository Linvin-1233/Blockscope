use crate::capacity::Capacity;
use crate::{
    AssetArgs, CliError, MeshOptionArgs, load_materials, parse_background, parse_texture_filter,
};
use blockscope_material::MaterialSet;
use blockscope_mesh::MeshLimits;
use blockscope_render::{LightingProfile, RenderBackend, RenderOptions};
use blockscope_video::{Ffmpeg, VideoFormat};
use clap::Args;
use serde::Deserialize;
use serde_json::{Value, json};
use std::fs;
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::time::Instant;

mod cache;
mod png;
mod video;
use cache::{CachedScene, cache_budget};

pub const PROTOCOL_VERSION: u32 = 6;
const DEFAULT_SIZE: u32 = 1024;
const DEFAULT_SUPERSAMPLE: u32 = 2;
const DEFAULT_ELEVATION: f32 = 30.0;
const DEFAULT_YAW: f32 = 45.0;

#[derive(Debug, Args)]
pub struct ServeArgs {
    #[command(flatten)]
    assets: AssetArgs,
    /// Rasterizer threads for requests that omit `threads`.
    #[arg(long, default_value_t = 0)]
    threads: u32,
    /// Parsed scenes and meshes to keep for repeated inputs.
    #[arg(long, default_value_t = 1)]
    cache: u32,
    /// Estimated cache budget in bytes; 0 uses half of available memory.
    #[arg(long, default_value_t = 0)]
    cache_bytes: u64,
    /// External ffmpeg executable used for MP4 and GIF jobs.
    #[arg(long, value_name = "PATH")]
    ffmpeg: Option<PathBuf>,
    #[command(flatten)]
    mesh: MeshOptionArgs,
    #[command(flatten)]
    content: crate::EntityContentArgs,
    #[command(flatten)]
    limits: crate::LimitArgs,
}

struct ServeContext {
    materials: Option<MaterialSet>,
    default_threads: u32,
    default_content: blockscope_entity_mesh::EntityContentOptions,
    force_limits: bool,
    ignore_block_entity_nbt: bool,
    cache_limit: usize,
    cache_bytes: u64,
    mesh_options: blockscope_mesh::MeshBuildOptions,
    mesh_limits: MeshLimits,
    ffmpeg: Option<Ffmpeg>,
    ffmpeg_error: Option<String>,
}

impl ServeContext {
    fn with_request_materials<T>(
        &mut self,
        prepare: impl FnOnce(&Self, Option<&MaterialSet>) -> T,
    ) -> T {
        let result = prepare(self, self.materials.as_ref());
        // Both successful snapshots and failed preparations must release the decoded catalog.
        if let Some(materials) = &mut self.materials {
            materials.clear_cached_assets();
        }
        result
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Message {
    Render(Box<RenderRequest>),
    Shutdown,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RenderRequest {
    id: String,
    input: InputRef,
    #[serde(default)]
    views: Vec<f32>,
    #[serde(default)]
    width: Option<u32>,
    #[serde(default)]
    height: Option<u32>,
    #[serde(default)]
    supersample: Option<u32>,
    #[serde(default)]
    elevation: Option<f32>,
    #[serde(default)]
    lighting: Option<String>,
    #[serde(default)]
    background: Option<String>,
    #[serde(default)]
    texture_filter: Option<String>,
    /// Rasterization backend: cpu, gpu, or auto (default).
    #[serde(default)]
    backend: Option<String>,
    /// PNG mesh streaming: auto (default), on, or off.
    #[serde(default)]
    stream_mesh: Option<String>,
    #[serde(default)]
    format: Option<String>,
    #[serde(default)]
    animation: Option<AnimationRequest>,
    #[serde(default)]
    encoder: Option<String>,
    #[serde(default)]
    quality: Option<String>,
    #[serde(default)]
    threads: Option<u32>,
    #[serde(default)]
    include_entities: Option<bool>,
    #[serde(default)]
    include_block_entity_details: Option<bool>,
    output_dir: PathBuf,
    #[serde(rename = "_pngStage")]
    png_stage: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AnimationRequest {
    keyframes: Vec<KeyframeRequest>,
    #[serde(default)]
    duration: Option<f64>,
    #[serde(default)]
    fps: Option<u32>,
    #[serde(default = "default_true", rename = "loop")]
    looped: bool,
    #[serde(default)]
    easing: Option<String>,
}

#[derive(Debug, Deserialize)]
struct KeyframeRequest {
    time: f64,
    yaw: f32,
    elevation: f32,
}

impl RenderRequest {
    fn content(&self, context: &ServeContext) -> blockscope_entity_mesh::EntityContentOptions {
        blockscope_entity_mesh::EntityContentOptions {
            include_entities: self
                .include_entities
                .unwrap_or(context.default_content.include_entities),
            include_block_entity_details: self
                .include_block_entity_details
                .unwrap_or(context.default_content.include_block_entity_details),
        }
    }
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize)]
struct InputRef {
    path: PathBuf,
    #[serde(default)]
    hash: Option<String>,
}

pub fn run(args: ServeArgs, line_limit: usize) -> Result<(), CliError> {
    if args.threads > crate::MAX_THREADS {
        return Err(CliError::input(format!(
            "INVALID_RENDER_OPTIONS: threads must be at most {}",
            crate::MAX_THREADS
        )));
    }
    let capacity = Capacity::detect();
    crate::warn_forced(args.limits.force_limits);
    let materials = load_materials(&args.assets)?;
    let (ffmpeg, ffmpeg_error) = match Ffmpeg::discover(args.ffmpeg.as_deref()) {
        Ok(ffmpeg) => (Some(ffmpeg), None),
        Err(error) => (None, Some(error.to_string())),
    };
    let mut cache: Vec<CachedScene> = Vec::new();
    let cache_limit = args.cache as usize;
    let cache_bytes = cache_budget(args.cache_bytes, &capacity);
    // Keep only the configured pool alive between jobs. Stages with the
    // same effective thread count share its lazy workers.
    let _workers =
        blockscope_parallel::Workers::new(blockscope_scene::worker_count(args.threads, usize::MAX));
    let mut context = ServeContext {
        default_content: args.content.options(),
        materials,
        default_threads: args.threads,
        force_limits: args.limits.force_limits,
        ignore_block_entity_nbt: args.limits.ignore_block_entity_nbt,
        cache_limit,
        cache_bytes,
        mesh_options: args.mesh.options(),
        // Capacity is fixed for the process lifetime, so detect the mesh cap
        // once instead of once per uncached job.
        mesh_limits: crate::mesh_limits(args.limits.force_limits),
        ffmpeg,
        ffmpeg_error,
    };

    let stdout = std::io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    write_line(
        &mut out,
        &hello(
            &capacity,
            cache_bytes,
            context.ffmpeg.as_ref(),
            context.ffmpeg_error.as_deref(),
        ),
    )?;

    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    loop {
        let line = match crate::file_io::read_line_limited(&mut input, line_limit) {
            Ok(crate::file_io::LineRead::Line(line)) => line,
            Ok(crate::file_io::LineRead::Eof) => break,
            Ok(crate::file_io::LineRead::TooLong) => {
                write_line(
                    &mut out,
                    &error_result(
                        "",
                        "INVALID_REQUEST",
                        &format!("request line exceeds {line_limit} bytes"),
                    ),
                )?;
                continue;
            }
            Ok(crate::file_io::LineRead::InvalidUtf8) => {
                write_line(
                    &mut out,
                    &error_result("", "INVALID_REQUEST", "request line is not valid UTF-8"),
                )?;
                continue;
            }
            Err(error) => {
                return Err(CliError::input(format!("IO_ERROR: stdin: {error}")));
            }
        };

        let line = line.trim();
        if line.is_empty() {
            continue;
        }

        match serde_json::from_str::<Message>(line) {
            Ok(Message::Shutdown) => {
                write_line(&mut out, &json!({ "type": "bye" }))?;
                return Ok(());
            }
            Ok(Message::Render(request)) => {
                let response = handle(*request, &mut cache, &mut context);
                write_line(&mut out, &response)?;
            }
            Err(error) => {
                write_line(
                    &mut out,
                    &error_result("", "INVALID_REQUEST", &error.to_string()),
                )?;
            }
        }
    }

    write_line(&mut out, &json!({ "type": "bye" }))?;
    Ok(())
}

fn hello(
    capacity: &Capacity,
    cache_bytes: u64,
    ffmpeg: Option<&Ffmpeg>,
    ffmpeg_error: Option<&str>,
) -> Value {
    let mut backends = vec!["cpu", "auto"];
    if cfg!(feature = "gpu") {
        backends.push("gpu");
    }
    json!({
        "type": "hello",
        "protocolVersion": PROTOCOL_VERSION,
        "engineVersion": env!("CARGO_PKG_VERSION"),
        "platform": &capacity.platform,
        "cores": capacity.cores,
        "cpuQuota": capacity.cpu_quota_milli.map(|milli| f64::from(milli) / 1000.0),
        "memoryLimitBytes": capacity.memory_limit_bytes,
        "memoryAvailableBytes": capacity.memory_available_bytes,
        "cacheBytes": cache_bytes,
        "suggestedWorkers": capacity.suggested_workers,
        "suggestedThreads": capacity.suggested_threads,
        "suggestedMaxQuads": capacity.suggested_max_quads,
        "defaultLod": 1,
        "backends": backends,
        "defaultTier": {
            "width": capacity.default_width,
            "height": capacity.default_height,
            "supersample": capacity.default_supersample,
        },
        "video": crate::video::hello_object(ffmpeg, ffmpeg_error),
    })
}

fn handle(
    request: RenderRequest,
    cache: &mut Vec<CachedScene>,
    context: &mut ServeContext,
) -> Value {
    let id = request.id.clone();
    let result = process(&request, cache, context);
    cache::trim_cache(cache, context.cache_bytes);
    match result {
        Ok(result) => result,
        Err(error) => {
            let code = error_code(&error.message);
            let retryable = matches!(
                code.as_str(),
                "PNG_ENCODE_FAILED"
                    | "TEMP_STORAGE_FAILED"
                    | "FFMPEG_FAILED"
                    | "VIDEO_TEMP_FAILED"
                    | "IO_ERROR"
                    | "INTERNAL_ERROR"
            );
            json!({
                "type": "result",
                "id": id,
                "ok": false,
                "error": { "code": code, "message": error.message, "retryable": retryable },
            })
        }
    }
}

fn process(
    request: &RenderRequest,
    cache: &mut Vec<CachedScene>,
    context: &mut ServeContext,
) -> Result<Value, CliError> {
    let started = Instant::now();
    validate_id(&request.id)?;

    if !request.input.path.is_absolute() {
        return Err(CliError::input(
            "INVALID_REQUEST: input.path must be absolute",
        ));
    }
    if !request.output_dir.is_absolute() {
        return Err(CliError::input(
            "INVALID_REQUEST: outputDir must be absolute",
        ));
    }
    let format = request
        .format
        .as_deref()
        .unwrap_or("png")
        .to_ascii_lowercase();
    match format.as_str() {
        "png" => {
            if request.animation.is_some() {
                return Err(CliError::input(
                    "ANIMATION_INVALID: animation requires mp4 or gif output",
                ));
            }
            if request.encoder.is_some() || request.quality.is_some() {
                return Err(CliError::input(
                    "INVALID_RENDER_OPTIONS: encoder and quality only apply to video output",
                ));
            }
        }
        "mp4" | "gif" => {
            let format = VideoFormat::parse(&format).expect("matched video formats");
            return video::process_video(request, cache, context, format, started);
        }
        other => {
            return Err(CliError::input(format!(
                "INVALID_REQUEST: format must be png, mp4, or gif, got '{other}'"
            )));
        }
    }

    let views = if request.views.is_empty() {
        vec![DEFAULT_YAW]
    } else {
        request.views.clone()
    };
    if views.len() > crate::MAX_VIEWS {
        return Err(CliError::input(format!(
            "INVALID_RENDER_OPTIONS: views must contain at most {} angles",
            crate::MAX_VIEWS
        )));
    }
    for yaw in &views {
        if !yaw.is_finite() || !(0.0..=360.0).contains(yaw) {
            return Err(CliError::input(format!(
                "INVALID_RENDER_OPTIONS: view angle '{yaw}' must be within 0..=360"
            )));
        }
    }

    crate::view_angles::validate_unique(&views)?;

    let lighting = LightingProfile::parse(request.lighting.as_deref().unwrap_or("simple-ao-v1"))
        .ok_or_else(|| {
            CliError::input(format!(
                "INVALID_RENDER_OPTIONS: unknown lighting profile '{}'",
                request.lighting.as_deref().unwrap_or_default()
            ))
        })?;
    let background = parse_background(request.background.as_deref().unwrap_or("transparent"))?;
    let texture_filter =
        parse_texture_filter(request.texture_filter.as_deref().unwrap_or("nearest"))?;
    let backend =
        RenderBackend::parse(request.backend.as_deref().unwrap_or("auto")).ok_or_else(|| {
            CliError::input(format!(
                "INVALID_RENDER_OPTIONS: unknown backend '{}'",
                request.backend.as_deref().unwrap_or_default()
            ))
        })?;

    fs::create_dir_all(&request.output_dir).map_err(|error| {
        CliError::input(format!(
            "IO_ERROR: {}: {error}",
            request.output_dir.display()
        ))
    })?;

    let view_options: Vec<RenderOptions> = views
        .iter()
        .map(|&yaw| {
            let mut options = RenderOptions {
                width: request.width.unwrap_or(DEFAULT_SIZE),
                height: request.height.unwrap_or(DEFAULT_SIZE),
                yaw,
                elevation: request.elevation.unwrap_or(DEFAULT_ELEVATION),
                background,
                lighting,
                supersample: request.supersample.unwrap_or(DEFAULT_SUPERSAMPLE),
                threads: request.threads.unwrap_or(context.default_threads),
                texture_filter,
                backend,
                ..Default::default()
            };
            crate::apply_render_limits(context.force_limits, &mut options);
            options
        })
        .collect();
    // Validate before parsing or meshing so a bad size, elevation, or thread
    // count cannot force a full expensive job.
    for options in &view_options {
        options.validate().map_err(CliError::from)?;
    }

    // A request override shares a pool across its stages, but cannot leave
    // an extra pool resident after the request.
    let _workers = request.threads.map(|threads| {
        blockscope_parallel::Workers::new(blockscope_scene::worker_count(threads, usize::MAX))
    });
    png::render(request, cache, context, view_options, started)
}

fn validate_id(id: &str) -> Result<(), CliError> {
    let valid = !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|value| value.is_ascii_alphanumeric() || value == '-' || value == '_');
    if valid {
        Ok(())
    } else {
        Err(CliError::input(
            "INVALID_REQUEST: id must be 1-64 characters of [A-Za-z0-9_-]",
        ))
    }
}

fn error_result(id: &str, code: &str, message: &str) -> Value {
    json!({
        "type": "result",
        "id": id,
        "ok": false,
        "error": { "code": code, "message": message, "retryable": false },
    })
}

fn error_code(message: &str) -> String {
    let prefix = message.split(':').next().unwrap_or_default();
    let known = !prefix.is_empty()
        && prefix
            .chars()
            .all(|value| value.is_ascii_uppercase() || value == '_');
    if known {
        prefix.to_string()
    } else {
        "INTERNAL_ERROR".to_string()
    }
}

fn write_line(out: &mut impl Write, value: &Value) -> Result<(), CliError> {
    serde_json::to_writer(&mut *out, value).map_err(CliError::internal)?;
    out.write_all(b"\n")
        .map_err(|error| CliError::input(format!("IO_ERROR: stdout: {error}")))?;
    out.flush()
        .map_err(|error| CliError::input(format!("IO_ERROR: stdout: {error}")))
}
