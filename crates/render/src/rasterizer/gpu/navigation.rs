//! One navigation index for blocks and supplemental geometry.
#[path = "focus.rs"]
mod focus;
#[cfg(test)]
#[path = "navigation_work.rs"]
mod work;
use super::residency::clusters::{Capture, Clusters};
use super::{GpuPresenter, PageResidencySession};
use crate::{RenderError, RenderOptions, RenderOutput, RenderStatistics};
use blockscope_entity_mesh::{
    PreparedSceneStream, SceneRenderReport, has_supplemental_geometry, prepare_scene_stream,
};
use blockscope_material::{MaterialSet, MaterialSnapshot};
use blockscope_mesh::{MeshLimits, PageMesher};
use blockscope_scene::{Bounds, Scene};
pub(super) use focus::Focus;
pub use focus::NavigationDetail;
use std::sync::Mutex;

/// Resources shared across resizes. The original material source is needed
/// for sign fonts, entity models and textures outside the block palette.
pub struct NavigationScene<'a> {
    scene: &'a Scene,
    content: Content<'a>,
    limits: MeshLimits,
}

enum Content<'a> {
    Blocks(Box<MaterialSnapshot>, Bounds, bool),
    Stream(Box<PreparedSceneStream<'a>>, Mutex<Option<Clusters>>),
}

impl<'a> NavigationScene<'a> {
    pub fn new(
        scene: &'a Scene,
        materials: &MaterialSet,
        limits: MeshLimits,
    ) -> Result<Self, RenderError> {
        let content = if !has_supplemental_geometry(scene, Default::default()) {
            let snapshot =
                materials.snapshot(scene.regions.iter().flat_map(|r| r.palette.iter().cloned()));
            materials
                .source()
                .check_texture_budget()
                .map_err(|e| RenderError::invalid(e.to_string()))?;
            let (bounds, fits_sphere) = blockscope_entity_mesh::static_block_framing(scene)
                .map_err(|e| RenderError::invalid(e.to_string()))?;
            Content::Blocks(Box::new(snapshot), bounds, fits_sphere)
        } else {
            // Store only the first upload's compact leaves. The stream stays
            // replayable for other lighting, adapters and subsequent opens.
            let mut capture = None;
            let source = if Clusters::candidate(scene) {
                let _ = std::thread::Builder::new()
                    .spawn(PageResidencySession::navigation_warmup(scene));
                let mut index = Clusters::default();
                let text = scene.statistics.entities == 0;
                let pool = Capture::new(text);
                // Leave room for cold Vulkan compilers. Outlined text has
                // more faces per record and needs fewer concurrent kernels
                // than mixed geometry (no tile projection or glass replay).
                let parallelism = std::thread::available_parallelism().map_or(1, usize::from);
                let divisor = if !text {
                    2
                } else if cfg!(windows) && !super::backend::context_initialized() {
                    3
                } else {
                    4
                };
                let lanes = parallelism - parallelism / divisor;
                let options = blockscope_entity_mesh::ScenePreparationOptions {
                    threads: lanes.max(2).min(parallelism) as u32,
                    ..Default::default()
                };
                let (stream, complete) = PreparedSceneStream::prepare_with_faces(
                    scene,
                    Some(materials),
                    &limits,
                    options,
                    |batch, page, quad| pool.push(batch, page, quad),
                    |page, batch| index.merge(page, batch, &pool),
                )
                .map_err(|e| RenderError::invalid(e.to_string()))?;
                if complete
                    && !stream.textures.has_effects()
                    && index.complete(stream.report.entities.quads, pool)
                {
                    capture = Some(index);
                }
                stream
            } else {
                prepare_scene_stream(scene, Some(materials), &limits, Default::default())
                    .map_err(|e| RenderError::invalid(e.to_string()))?
            };
            Content::Stream(Box::new(source), Mutex::new(capture))
        };
        Ok(Self {
            scene,
            content,
            limits,
        })
    }

    pub fn report(&self) -> Option<&SceneRenderReport> {
        match &self.content {
            Content::Blocks(..) => None,
            Content::Stream(p, _) => Some(&p.report),
        }
    }

    /// Page residency cannot describe unavailable models, textures, or effects.
    /// Report these separately even when the entire index is resident.
    pub fn content_warnings(&self) -> u64 {
        let (materials, diagnostics) = match &self.content {
            Content::Blocks(snapshot, ..) => (snapshot.diagnostics(), 0),
            Content::Stream(p, _) => (&p.report.resources.materials, p.report.diagnostics.len()),
        };
        diagnostics as u64
            + materials.missing_models
            + materials.missing_textures
            + materials.missing_blockstates
    }

    pub fn render_bounds(&self) -> Bounds {
        match &self.content {
            Content::Blocks(_, bounds, _) => *bounds,
            Content::Stream(p, _) => p.render_bounds,
        }
    }

    pub fn rotation_bounds(&self) -> Bounds {
        match &self.content {
            Content::Blocks(_, _, true) => self.scene.bounds,
            _ => self.render_bounds(),
        }
    }

    pub fn open(&self, options: &RenderOptions) -> Result<NavigationSession<'_>, RenderError> {
        let mut session = self.open_base(options)?;
        if options.camera_zoom.is_some()
            && session.needs_detail(options)?
            && let Some(detail) = self.detail(options)?
        {
            session.accept_detail(detail, options)?;
        }
        Ok(session)
    }

    fn open_base(&self, options: &RenderOptions) -> Result<NavigationSession<'_>, RenderError> {
        let mut view = options.clone();
        view.render_bounds.get_or_insert(self.render_bounds());
        view.validate()?;
        let (snapshot, textures, extra) = match &self.content {
            Content::Blocks(s, ..) => (s.as_ref(), s.textures(), None),
            Content::Stream(p, capture) => (
                &p.snapshot,
                &p.textures,
                Some((p.as_ref(), capture.lock().unwrap().take())),
            ),
        };
        // Only bypass the page index when the full grid cannot fit.
        let overlap = self
            .scene
            .diagnostics
            .iter()
            .any(|d| d.code == blockscope_scene::DiagnosticCode::RegionOverlap);
        if extra.is_none() && !overlap && !PageResidencySession::full_grid_possible(self.scene) {
            return Ok(NavigationSession {
                rays: PageResidencySession::overview(self.scene, snapshot, &view)?,
                bounds: self.render_bounds(),
                focus: None,
            });
        }
        let mesher = PageMesher::new(self.scene, snapshot, &self.limits, Default::default())
            .map_err(|e| RenderError::invalid(e.to_string()))?;
        let rays = PageResidencySession::navigation(
            mesher,
            self.scene,
            &view,
            Some(textures),
            16_384,
            u64::MAX,
            32,
            extra,
        )?;
        if rays.navigation_cell_size().is_none() {
            return Err(RenderError::unavailable("navigation index unavailable"));
        }
        Ok(NavigationSession {
            rays,
            bounds: self.render_bounds(),
            focus: None,
        })
    }
}

pub struct NavigationSession<'a> {
    rays: PageResidencySession<'a>,
    bounds: Bounds,
    focus: Option<Focus>,
}

impl NavigationSession<'_> {
    /// Replace only frame-sized resources, keeping the navigation index and atlas.
    /// Pass the associated presenter when drawing to a window.
    pub fn resize(
        &mut self,
        view: &RenderOptions,
        presenter: Option<&mut GpuPresenter<'_>>,
    ) -> Result<(), RenderError> {
        let base = &self.rays.base_options;
        if (view.width, view.height) == (base.width, base.height) {
            return Ok(());
        }
        if view.supersample != base.supersample {
            return Err(RenderError::invalid(
                "frame supersample must match the page session",
            ));
        }
        view.validate()?;
        let old = self.rays.frame_texture().clone();
        self.rays.resize_navigation(view)?;
        if let Some(presenter) = presenter {
            presenter.replace_source(&old, self.rays.frame_texture())?;
        }
        Ok(())
    }

    /// Clip block-only navigation at the orthographic target plane.
    pub fn set_interior(&mut self, enabled: bool) {
        self.rays.set_interior(enabled);
    }

    pub fn is_overview(&self) -> bool {
        self.rays
            .navigation_cell_size()
            .is_some_and(|size| size > 1)
    }

    /// A focused index is temporary even when the first frame is exact.
    pub fn can_load_detail(&self) -> bool {
        self.is_overview() || self.rays.has_overview()
    }

    pub fn mode(&self) -> String {
        match self.rays.navigation_cell_size() {
            Some(1) => "Ray".into(),
            Some(n) => format!("Overview {n}³"),
            None => "Pages".into(),
        }
    }

    pub fn render_frame_no_readback(
        &mut self,
        options: &RenderOptions,
    ) -> Result<RenderStatistics, RenderError> {
        let mut view = options.clone();
        view.render_bounds.get_or_insert(self.bounds);
        self.select(&view)?;
        self.rays.render_frame_no_readback(&view)
    }

    pub fn wait_for_gpu(&self) -> Result<(), RenderError> {
        self.rays.wait_for_gpu()
    }
    pub fn readback_frame(&self) -> Result<RenderOutput, RenderError> {
        self.rays.readback_frame()
    }
    pub fn create_presenter<'w>(
        &self,
        target: impl Into<wgpu::SurfaceTarget<'w>>,
        width: u32,
        height: u32,
    ) -> Result<GpuPresenter<'w>, RenderError> {
        self.rays.create_presenter(target, width, height)
    }
    pub fn present(
        &mut self,
        presenter: &mut GpuPresenter<'_>,
        options: &RenderOptions,
    ) -> Result<Option<RenderStatistics>, RenderError> {
        let source = self.rays.frame_texture().clone();
        presenter.present_with(&source, || self.render_frame_no_readback(options))
    }
}
