//! Native navigation viewer. Only open trusted local schematics and resource jars.
use blockscope_core::{DecodeLimits, LitematicFile, LitematicLimits};
use blockscope_material::{AssetSource, MaterialSet};
use blockscope_mesh::MeshLimits;
use blockscope_render::{
    Camera, GpuPresenter, NavigationScene, NavigationSession, PageResidencySession, RenderBackend,
    RenderOptions,
};
use blockscope_scene::Scene;
use clap::Parser;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowId};

#[path = "viewer/loading.rs"]
mod loading;
#[path = "viewer/scale.rs"]
mod scale;
use scale::Scale;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Parser)]
#[command(
    about = "Open a trusted local .litematic. Left drag: rotate. Right/middle: pan. Scroll: zoom about center. I: cut at center (blocks). Home: reset. Esc: close."
)]
struct Args {
    schematic: PathBuf,
    /// Client jar, or directory of client jars to match by world_version.
    jar: PathBuf,
    #[arg(long, default_value = "1280")]
    width: NonZeroU32,
    #[arg(long, default_value = "720")]
    height: NonZeroU32,
    /// Reduce resolution during expensive camera motion. Toggle with R.
    #[arg(long)]
    adaptive_resolution: bool,
    /// Rendering target for adaptive resolution, independent of display refresh.
    #[arg(long, default_value = "90")]
    target_fps: NonZeroU32,
    /// Rotate at the requested render resolution and close after N presented frames.
    #[arg(long)]
    frames: Option<NonZeroU32>,
    /// Draw without a window. With --frames, measure rotation after the first frame.
    #[arg(long)]
    offscreen: bool,
    /// Initial magnification relative to the fitted view.
    #[arg(long)]
    zoom: Option<f64>,
    #[arg(long)]
    yaw: Option<f32>,
    #[arg(long)]
    elevation: Option<f32>,
    /// Start block rays at the center plane. Toggle with I.
    #[arg(long)]
    interior: bool,
    /// Save the initial offscreen view.
    #[arg(long, requires = "offscreen")]
    output: Option<PathBuf>,
}

struct Viewer<'a> {
    home: (f32, f32),
    scene: &'a NavigationScene<'a>,
    options: RenderOptions,
    presenter: Option<GpuPresenter<'static>>,
    session: NavigationSession<'a>,
    button: Option<MouseButton>,
    cursor: Option<PhysicalPosition<f64>>,
    motion_until: Option<Instant>,
    scale: Scale,
    interior: bool,
    detail: Option<loading::Detail<'a>>,
    shown: Option<(bool, u32, u32, bool, bool, &'static str)>,
    performance: String,
    resize_at: Option<Instant>,
    limit: Option<NonZeroU32>,
    frames: u64,
    start_yaw: f32,
    last: Option<Instant>,
    intervals: Vec<f64>,
}

impl<'a> Viewer<'a> {
    fn drawable(&self, size: PhysicalSize<u32>) -> bool {
        f64::from(size.width.min(size.height)) > 2. * f64::from(self.options.padding)
    }

    fn configure(&mut self, window: &Arc<Window>) -> Result<()> {
        let size = window.inner_size();
        self.resize_at = None;
        self.last = None;
        self.intervals.clear();
        if !self.drawable(size) {
            return Ok(());
        }
        // The desktop can constrain a benchmark window to less than 4K.
        if self.limit.is_none()
            || !self.drawable(PhysicalSize::new(self.options.width, self.options.height))
        {
            self.options.width = size.width;
            self.options.height = size.height;
        }
        eprintln!("surface {}x{} FIFO", size.width, size.height);
        let session = &mut self.session;
        session.resize(&motion_view(&self.options, 1.), None)?;
        let mut presenter = session.create_presenter(window.clone(), size.width, size.height)?;
        presenter.use_fifo();
        self.presenter = Some(presenter);
        window.request_redraw();
        Ok(())
    }

    fn drag(&mut self, dx: f64, dy: f64) -> Result<()> {
        if dx == 0. && dy == 0. {
            return Ok(());
        }
        let o = &mut self.options;
        match self.button {
            Some(MouseButton::Left) => {
                o.yaw = (o.yaw + dx as f32 * 0.25).rem_euclid(360.);
                o.elevation = (o.elevation + dy as f32 * 0.25).clamp(-89.9, 89.9);
            }
            Some(MouseButton::Right | MouseButton::Middle) => {
                let c = Camera::new(&self.scene.render_bounds(), o)?;
                o.camera_target = Some(std::array::from_fn(|i| {
                    c.center()[i] + (dy * c.up()[i] - dx * c.right()[i]) / c.scale()
                }));
                // Sphere fit changes radius when the target moves. Keep world scale fixed.
                let after = Camera::new(&self.scene.render_bounds(), o)?;
                o.camera_zoom = Some(o.camera_zoom.unwrap_or(1.) * c.scale() / after.scale());
            }
            _ => return Ok(()),
        }
        self.motion_until = Some(Instant::now() + Duration::from_millis(90));
        Ok(())
    }

    fn draw(&mut self, window: &Window, events: &ActiveEventLoop) -> Result<()> {
        let Some(presenter) = &mut self.presenter else {
            return Ok(());
        };
        let session = &mut self.session;
        if self.limit.is_some() {
            self.options.yaw = rotation(self.start_yaw, self.frames);
        }
        let moving = self.limit.is_some() || self.motion_until.is_some_and(|t| Instant::now() < t);
        let view = motion_view(&self.options, self.scale.ratio(moving));
        session.resize(&view, Some(presenter))?;
        let loading = if let Some(detail) = &mut self.detail {
            detail.update(session, &view, &self.scene.render_bounds())?
        } else {
            ""
        };
        window.pre_present_notify();
        if let Some(stats) = session.present(presenter, &view)? {
            if self.limit.is_some() && std::env::var_os("BLOCKSCOPE_RESIDENCY_TRACE").is_some() {
                eprintln!("{:?}", presenter.timings());
            }
            if self.scale.enabled {
                // Exclude FIFO acquisition: a 60 Hz display cannot be sped up by scaling.
                let wait = Instant::now();
                session.wait_for_gpu()?;
                let timings = presenter.timings();
                let seconds = wait.elapsed().as_secs_f64() + timings.render_submit_us as f64 * 1e-6;
                self.scale.observe(seconds, moving);
            }
            if stats.missing_pages != 0 {
                return Err("Incomplete navigation frame".into());
            }
            self.frames += 1;
            let now = Instant::now();
            if let Some(last) = self.last.replace(now) {
                self.intervals.push((now - last).as_secs_f64() * 1000.);
            }
            let done = self
                .limit
                .is_some_and(|n| self.frames >= u64::from(n.get()));
            let elapsed = self.intervals.iter().sum::<f64>();
            let refresh =
                !self.intervals.is_empty() && (done || (self.limit.is_none() && elapsed >= 500.));
            if refresh {
                let n = self.intervals.len();
                self.intervals.sort_unstable_by(f64::total_cmp);
                let fps = 1000. * n as f64 / elapsed;
                let p95 = self.intervals[(n * 95).div_ceil(100) - 1];
                self.performance = format!(" | {fps:.1} FPS | p95 {p95:.2} ms | FIFO");
            }
            let shown = (
                self.scale.enabled,
                view.width,
                view.height,
                self.interior,
                session.is_overview(),
                loading,
            );
            if refresh || self.shown != Some(shown) {
                self.shown = Some(shown);
                let state = if self.scale.enabled { "on" } else { "off" };
                let mut title = format!(
                    "Blockscope | {} | Adaptive (R): {state} | {}x{}{}",
                    session.mode(),
                    view.width,
                    view.height,
                    self.performance
                );
                title.push_str(loading);
                if self.interior {
                    title.push_str(" | Interior (I)");
                }
                let warnings = self.scene.content_warnings();
                if warnings != 0 {
                    title.push_str(&format!(" | {warnings} content warnings"));
                }
                window.set_title(&title);
                if done && refresh {
                    eprintln!(
                        "{title} | presented={} max={:.2} ms",
                        self.frames,
                        self.intervals.last().unwrap()
                    );
                }
            }
            if refresh {
                self.intervals.clear();
            }
            if done {
                session.wait_for_gpu()?;
                events.exit();
                return Ok(());
            }
        }
        window.request_redraw();
        Ok(())
    }

    fn handle(
        &mut self,
        window: &Arc<Window>,
        events: &ActiveEventLoop,
        event: WindowEvent,
    ) -> Result<()> {
        match event {
            WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() => {
                match event.logical_key {
                    Key::Character(c) if !event.repeat && c.eq_ignore_ascii_case("r") => {
                        self.scale.enabled = !self.scale.enabled;
                        self.scale.reset();
                        window.request_redraw();
                    }
                    Key::Character(c)
                        if !event.repeat
                            && c.eq_ignore_ascii_case("i")
                            && self.scene.report().is_none() =>
                    {
                        self.interior = !self.interior;
                        self.session.set_interior(self.interior);
                        window.request_redraw();
                    }
                    Key::Named(NamedKey::Home) => {
                        window.request_redraw();
                        self.interior = false;
                        self.session.set_interior(false);
                        self.motion_until = None;
                        self.options.camera_target = None;
                        self.options.camera_zoom = None;
                        (self.options.yaw, self.options.elevation) = self.home;
                    }
                    _ => {}
                }
            }
            WindowEvent::Focused(false) | WindowEvent::CursorLeft { .. } => {
                self.button = None;
                self.motion_until = None;
                self.cursor = None;
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.button = (state == ElementState::Pressed).then_some(button);
                if state == ElementState::Released {
                    self.motion_until = None;
                    window.request_redraw();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                if let Some(old) = self.cursor.replace(position) {
                    self.drag(position.x - old.x, position.y - old.y)?;
                    if self.button.is_some() {
                        window.request_redraw();
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let steps = match delta {
                    MouseScrollDelta::LineDelta(_, y) => f64::from(y),
                    MouseScrollDelta::PixelDelta(p) => p.y / 80.,
                };
                wheel_zoom(&mut self.options, &self.scene.render_bounds(), steps)?;
                if steps != 0. {
                    window.request_redraw();
                    self.motion_until = Some(Instant::now() + Duration::from_millis(90));
                }
            }
            WindowEvent::Resized(size) => {
                if !self.drawable(size) {
                    self.resize_at = None;
                    self.last = None;
                    self.cursor = None;
                    if let Some(presenter) = &mut self.presenter {
                        presenter.resize(0, 0)?;
                    }
                    return Ok(());
                }
                if self.presenter.is_none() {
                    return self.configure(window);
                }
                if let Some(presenter) = &mut self.presenter {
                    presenter.resize(size.width, size.height)?;
                }
                // Stretch during live resize, then replace just the frame targets.
                self.resize_at = (self.limit.is_none()
                    && size != PhysicalSize::new(self.options.width, self.options.height))
                .then(|| Instant::now() + Duration::from_millis(150));
                window.request_redraw();
            }
            WindowEvent::Occluded(hidden) => {
                self.last = None;
                if !hidden {
                    window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => {
                let size = window.inner_size();
                if !self.drawable(size) {
                    return Ok(());
                }
                if self.resize_at.is_some_and(|at| Instant::now() >= at) {
                    self.resize_at = None;
                    if size != PhysicalSize::new(self.options.width, self.options.height) {
                        self.options.width = size.width;
                        self.options.height = size.height;
                        self.scale.reset();
                        self.last = None;
                        self.intervals.clear();
                    }
                }
                if let Err(error) = self.draw(window, events) {
                    if self.limit.is_some()
                        || !error
                            .downcast_ref::<blockscope_render::RenderError>()
                            .is_some_and(|e| {
                                e.code
                                    == blockscope_render::RenderErrorCode::NavigationBudgetExceeded
                            })
                    {
                        return Err(error);
                    }
                    window.set_title("Blockscope | View exceeds budget — rotate, zoom or resize");
                    self.shown = None;
                    self.last = None;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn motion_view(native: &RenderOptions, ratio: f64) -> RenderOptions {
    let mut view = native.clone();
    let ratio = ratio
        * (f64::from(RenderOptions::MAX_DIMENSION) / f64::from(native.width.max(native.height)))
            .min(1.);
    if ratio < 1. {
        view.width = (f64::from(native.width) * ratio).round().max(1.) as u32;
        view.height = (f64::from(native.height) * ratio).round().max(1.) as u32;
        // Sphere fit uses the shorter side. Keep the same fractional border.
        view.padding *= view.width.min(view.height) as f32 / native.width.min(native.height) as f32;
    }
    view
}

#[test]
fn window_scales_5k_to_a_supported_frame() {
    let view = motion_view(
        &RenderOptions {
            width: 5120,
            height: 2880,
            supersample: 1,
            ..Default::default()
        },
        1.,
    );
    assert_eq!((view.width, view.height), (4096, 2304));
    view.validate().unwrap();
}

const WINDOW_MIN: PhysicalSize<u32> = PhysicalSize::new(160, 120);

fn initial_view(width: u32, height: u32, offscreen: bool) -> Result<RenderOptions> {
    let view = RenderOptions {
        width: if offscreen {
            width
        } else {
            width.max(WINDOW_MIN.width)
        },
        height: if offscreen {
            height
        } else {
            height.max(WINDOW_MIN.height)
        },
        supersample: 1,
        ..Default::default()
    };
    if offscreen {
        view.validate()?;
    }
    Ok(view)
}

#[test]
fn offscreen_requires_a_drawable_frame() {
    assert!(initial_view(1, 1, true).is_err());
}

#[test]
fn loading_uses_the_window_minimum_before_resize_events_arrive() {
    let view = initial_view(1, 1, false).unwrap();
    motion_view(&view, 1.).validate().unwrap();
}

fn client_jar(path: PathBuf, version: i32) -> Result<PathBuf> {
    if !path.is_dir() {
        return Ok(path);
    }
    let mut best = None;
    let mut files = std::fs::read_dir(path)?
        .map(|e| e.map(|entry| entry.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    files.sort_unstable();
    for file in files {
        if file.extension().is_none_or(|ext| ext != "jar") {
            continue;
        }
        let mut source = AssetSource::new();
        source.add_jar(&file)?;
        let Some(json) = source.read("version.json")? else {
            continue;
        };
        let info: serde_json::Value = serde_json::from_slice(&json)?;
        let Some(world) = info["world_version"].as_i64() else {
            continue;
        };
        let candidate = (world.abs_diff(i64::from(version)), world, file);
        if best.as_ref().is_none_or(|prev| &candidate < prev) {
            best = Some(candidate);
        }
        // Paths are in tie-break order, so the first exact match wins.
        if world == i64::from(version) {
            break;
        }
    }
    let (_, world, file) = best.ok_or("no client jar with a world_version")?;
    eprintln!(
        "MinecraftDataVersion {version}: {} ({world})",
        file.display()
    );
    Ok(file)
}

fn prepare<'a>(
    args: &Args,
    options: RenderOptions,
    scene: &'a mut Option<Scene>,
    prepared: &'a mut Option<NavigationScene<'a>>,
) -> Result<(&'a NavigationScene<'a>, RenderOptions)> {
    let scene = scene.insert(
        LitematicFile::parse_for_render(
            &std::fs::read(&args.schematic)?,
            &DecodeLimits {
                max_input_bytes: 1 << 36,
                max_decompressed_bytes: 1 << 36,
                max_total_bytes: 2 << 30,
                max_array_len: i32::MAX as usize,
                max_tags: 1_000_000_000,
                max_list_len: i32::MAX as usize,
                ..Default::default()
            },
            &LitematicLimits {
                compact_layers: true,
                max_volume_per_region: 1_000_000_000_000,
                max_total_volume: 1_000_000_000_000,
                max_regions: 65536,
                max_entities: i32::MAX as usize,
                ..Default::default()
            },
        )?
        .into_render_scene()?,
    );
    let scene = &*scene;
    {
        // Opening waits on the shared device and selected pipeline. Waiting
        // here would serialize driver compilation with block indexing.
        std::thread::Builder::new().spawn(PageResidencySession::navigation_warmup(scene))?;
        let mut source = AssetSource::new();
        source.add_jar(&client_jar(
            args.jar.clone(),
            scene.metadata.minecraft_data_version,
        )?)?;
        let materials = MaterialSet::open(source)?;
        let prepared = prepared.insert(NavigationScene::new(
            scene,
            &materials,
            MeshLimits {
                max_pages: usize::MAX,
                max_quads: usize::MAX,
                max_vertices: usize::MAX,
            },
        )?);
        if prepared.content_warnings() != 0 {
            eprintln!("Content warnings: {}", prepared.content_warnings());
        }
        if let Some(report) = prepared.report() {
            for diagnostic in &report.diagnostics {
                eprintln!("{}: {}", diagnostic.code, diagnostic.message);
            }
        }
        let home = if scene.statistics.non_air == 0
            && scene.bounds.size()[2] == 1
            && scene.statistics.entities > 0
        {
            (0., 0.)
        } else {
            (45., 30.)
        };
        let options = RenderOptions {
            yaw: home.0,
            elevation: home.1,
            sphere_fit: true,
            render_bounds: Some(prepared.rotation_bounds()),
            backend: RenderBackend::Gpu,
            ..options
        };
        Ok((&*prepared, options))
    }
}

fn open<'a>(
    args: &Args,
    prepared: &'a NavigationScene<'a>,
    options: RenderOptions,
) -> Result<Viewer<'a>> {
    let home = (options.yaw, options.elevation);
    let mut options = options;
    options.yaw = args.yaw.unwrap_or(home.0);
    options.elevation = args.elevation.unwrap_or(home.1);
    options.camera_zoom = args.zoom;
    let view = motion_view(&options, 1.);
    let mut session = prepared.open(&view)?;
    if args.interior && prepared.report().is_some() {
        return Err("Interior requires a block-only scene".into());
    }
    session.set_interior(args.interior);
    eprintln!("{}x{} {}", view.width, view.height, session.mode());
    Ok(Viewer {
        home,
        start_yaw: options.yaw,
        interior: args.interior,
        scene: prepared,
        options,
        presenter: None,
        session,
        button: None,
        cursor: None,
        motion_until: None,
        scale: Scale::new(args.adaptive_resolution, args.target_fps.get()),
        detail: None,
        shown: None,
        performance: String::new(),
        resize_at: None,
        limit: args.frames,
        frames: 0,
        last: None,
        intervals: Vec::new(),
    })
}

fn main() -> Result<()> {
    let boot = Instant::now();
    let args = Args::parse();
    let options = initial_view(args.width.get(), args.height.get(), args.offscreen)?;
    if !args.offscreen {
        return loading::run(args, options);
    }
    let mut scene = None;
    let mut prepared = None;
    let (prepared, options) = prepare(&args, options, &mut scene, &mut prepared)?;
    let mut viewer = open(&args, prepared, options)?;
    let stats = viewer.session.render_frame_no_readback(&viewer.options)?;
    viewer.session.wait_for_gpu()?;
    if stats.missing_pages != 0 {
        return Err("Incomplete frame".into());
    }
    eprintln!(
        "{} frame complete; missing=0 first={:.3}s",
        viewer.session.mode(),
        boot.elapsed().as_secs_f64()
    );
    if let Some(output) = args.output {
        blockscope_render::write_png(
            &viewer.session.readback_frame()?,
            &mut std::fs::File::create(output)?,
        )?;
    }
    if let Some(frames) = args.frames {
        viewer.button = Some(MouseButton::Left);
        let start = Instant::now();
        let mut overview = viewer.session.is_overview();
        for i in 0..frames.get() {
            viewer.drag(3., 0.5)?;
            let stats = viewer.session.render_frame_no_readback(&viewer.options)?;
            if overview != viewer.session.is_overview() {
                overview = !overview;
                eprintln!("rotation frame {}: {}", i + 1, viewer.session.mode());
            }
            viewer.session.wait_for_gpu()?;
            if stats.missing_pages != 0 {
                return Err("Incomplete frame".into());
            }
        }
        eprintln!(
            "{} frames missing=0 fps={:.2}",
            frames,
            f64::from(frames.get()) / start.elapsed().as_secs_f64()
        );
    }
    Ok(())
}

fn rotation(start_yaw: f32, frames: u64) -> f32 {
    (start_yaw + frames as f32 * 0.75) % 360.
}

#[test]
fn window_rotation_starts_at_requested_yaw() {
    assert_eq!(rotation(123., 0), 123.);
    assert_eq!(rotation(123., 1), 123.75);
}

fn wheel_zoom(
    options: &mut RenderOptions,
    bounds: &blockscope_scene::Bounds,
    steps: f64,
) -> Result<()> {
    let zoom = options.camera_zoom.unwrap_or(1.) * 1.15_f64.powf(steps);
    let camera = Camera::new(bounds, options)?;
    let limit = (options.camera_zoom.unwrap_or(1.) * 512. / camera.scale()).max(1024.);
    options.camera_zoom = Some(zoom.clamp(0.02, limit));
    Ok(())
}

#[test]
fn zoom_after_panning_can_resolve_texels_on_a_large_disk() {
    let bounds = blockscope_scene::Bounds {
        min: [0; 3],
        max_exclusive: [26560, 380, 26560],
    };
    let mut view = initial_view(640, 360, true).unwrap();
    view.sphere_fit = true;
    view.camera_target = Some([24000., 190., 13280.]);
    wheel_zoom(&mut view, &bounds, 80.).unwrap();
    let close = Camera::new(&bounds, &view).unwrap();
    assert!(
        close.scale() >= 32.,
        "less than two pixels per texel: {} px/block",
        close.scale()
    );
    wheel_zoom(&mut view, &bounds, -1.).unwrap();
    let wider = Camera::new(&bounds, &view).unwrap();
    assert_eq!(wider.center(), close.center());
    assert!((close.scale() / wider.scale() - 1.15).abs() < 1e-6);
}
