use super::*;
use std::sync::mpsc::{self, Receiver};

fn load_result<T>(job: impl FnOnce() -> Result<T>) -> std::result::Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        job().map_err(|e| e.to_string())
    }))
    .unwrap_or_else(|_| Err("viewer loading thread panicked".into()))
}

#[test]
fn loader_panic_returns_an_error_to_the_event_loop() {
    let result = std::thread::spawn(|| load_result::<()>(|| panic!("load failed"))).join();
    assert!(matches!(result, Ok(Err(_))));
}

fn opening_size(
    requested: PhysicalSize<u32>,
    drawable: PhysicalSize<u32>,
    benchmark: bool,
) -> PhysicalSize<u32> {
    if benchmark { requested } else { drawable }
}

#[test]
fn opening_budget_tracks_the_drawable_during_loading() {
    let large = PhysicalSize::new(2048, 2048);
    let small = PhysicalSize::new(1280, 720);
    assert_eq!(opening_size(large, small, false), small);
    assert_eq!(opening_size(small, large, false), large);
    assert_eq!(opening_size(large, small, true), large);
}

#[derive(Debug)]
enum Progress {
    Prepared,
    Opened(PhysicalSize<u32>),
    Failed(String),
}

// The scene and index borrow their inputs for the lifetime of the event loop.
pub(super) fn run(args: Args, options: RenderOptions) -> Result<()> {
    let events = EventLoop::<Progress>::with_user_event().build()?;
    events.set_control_flow(ControlFlow::Wait);
    let proxy = events.create_proxy();
    let mut scene = None;
    let mut prepared = None;
    let (send, receive) = mpsc::channel();
    let (request, sizes) = mpsc::channel();
    std::thread::scope(|scope| {
        let mut app = App {
            size: PhysicalSize::new(options.width, options.height),
            benchmark: args.frames.is_some(),
            padding: options.padding,
            request: Some(request),
            ready: false,
            window: None,
            viewer: None,
            receive,
            error: None,
        };
        scope.spawn(|| {
            let result = load_result(|| {
                let (scene, mut options) = prepare(&args, options, &mut scene, &mut prepared)?;
                proxy.send_event(Progress::Prepared)?;
                for size in sizes {
                    options.width = size.width;
                    options.height = size.height;
                    let result = open(&args, scene, options.clone()).map_err(|e| e.to_string());
                    if send.send(result).is_err() {
                        break;
                    }
                    proxy.send_event(Progress::Opened(size))?;
                }
                Ok(())
            });
            if let Err(error) = result {
                let _ = proxy.send_event(Progress::Failed(error));
            }
        });
        events.run_app(&mut app)?;
        app.error.map_or(Ok(()), Err)
    })
}

struct App<'a> {
    size: PhysicalSize<u32>,
    benchmark: bool,
    padding: f32,
    request: Option<mpsc::Sender<PhysicalSize<u32>>>,
    ready: bool,
    window: Option<Arc<Window>>,
    viewer: Option<Viewer<'a>>,
    receive: Receiver<std::result::Result<Viewer<'a>, String>>,
    error: Option<Box<dyn std::error::Error>>,
}

impl App<'_> {
    fn drawable_size(&self) -> Option<PhysicalSize<u32>> {
        let size = self.window.as_ref()?.inner_size();
        (f64::from(size.width.min(size.height)) > 2. * f64::from(self.padding))
            .then(|| opening_size(self.size, size, self.benchmark))
    }

    fn request_open(&mut self) {
        if self.ready
            && let Some(size) = self.drawable_size()
        {
            self.ready = false;
            let _ = self.request.as_ref().unwrap().send(size);
        }
    }

    fn fail(&mut self, events: &ActiveEventLoop, error: Box<dyn std::error::Error>) {
        self.error = Some(error);
        events.exit();
    }
}

impl ApplicationHandler<Progress> for App<'_> {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let title = "Blockscope | Loading…";
        let attributes = Window::default_attributes()
            .with_title(title)
            .with_inner_size(self.size)
            .with_min_inner_size(WINDOW_MIN);
        match events.create_window(attributes) {
            Ok(window) => {
                self.window = Some(Arc::new(window));
                eprintln!("{title}");
                self.request_open();
            }
            Err(error) => self.fail(events, error.into()),
        }
    }

    fn user_event(&mut self, events: &ActiveEventLoop, progress: Progress) {
        match progress {
            Progress::Failed(error) => return self.fail(events, error.into()),
            Progress::Prepared => {}
            Progress::Opened(size) => {
                let Ok(result) = self.receive.recv() else {
                    return self.fail(events, "loader disconnected".into());
                };
                // A resize during upload invalidates both Overview and budget errors.
                if self.drawable_size() == Some(size) {
                    self.request = None;
                    match result {
                        Ok(mut viewer) => {
                            if let Err(error) = viewer.configure(self.window.as_ref().unwrap()) {
                                return self.fail(events, error);
                            }
                            self.viewer = Some(viewer);
                        }
                        Err(error) => self.fail(events, error.into()),
                    }
                    return;
                }
            }
        }
        self.ready = true;
        self.request_open();
    }

    fn window_event(&mut self, events: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(window) = &self.window else { return };
        if matches!(event, WindowEvent::CloseRequested)
            || matches!(&event, WindowEvent::KeyboardInput { event, .. }
                if event.state.is_pressed() && event.logical_key == Key::Named(NamedKey::Escape))
        {
            if self.viewer.is_none() {
                // Leaving the scope would wait for potentially blocking file reads.
                // Windowed loading is read-only; only --offscreen can write a PNG.
                std::process::exit(0);
            }
            window.set_visible(false);
            events.exit();
        } else if self.ready && matches!(event, WindowEvent::Resized(_)) {
            self.request_open();
        } else if let Some(viewer) = &mut self.viewer
            && let Err(error) = viewer.handle(window, events, event)
        {
            self.fail(events, error);
        }
    }
}
