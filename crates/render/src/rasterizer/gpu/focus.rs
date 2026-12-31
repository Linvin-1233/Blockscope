use super::*;
use crate::Camera;

// Keep a margin on all four edges so a drag can reuse the same complete
// bundle of rays. The depth range is always the whole scene.
pub(in super::super) struct Focus {
    camera: Camera,
    half: [f64; 2],
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.into_iter().zip(b).map(|(a, b)| a * b).sum()
}

impl Focus {
    pub(super) fn new(camera: Camera, view: &RenderOptions) -> Self {
        let half = [view.internal_width(), view.internal_height()]
            .map(|n| f64::from(n) * 0.5 / camera.scale() + 24.);
        Self { camera, half }
    }

    pub(in super::super) fn includes(&self, origin: [i32; 3]) -> bool {
        let delta = std::array::from_fn(|i| f64::from(origin[i]) + 8. - self.camera.center()[i]);
        // Half a page plus a two-cell halo for overhangs and AO probes.
        [self.camera.right(), self.camera.up()]
            .into_iter()
            .zip(self.half)
            .all(|(axis, half)| {
                dot(delta, axis).abs() <= half + 10. * axis.map(f64::abs).iter().sum::<f64>()
            })
    }

    fn covers(&self, bounds: Bounds, view: &RenderOptions) -> Result<bool, RenderError> {
        let c = Camera::new(&bounds, view)?;
        let delta = std::array::from_fn(|i| c.center()[i] - self.camera.center()[i]);
        let depth = (0..3)
            .map(|i| {
                c.forward()[i].abs()
                    * ((bounds.min[i] as f64 - c.center()[i])
                        .abs()
                        .max((bounds.max_exclusive[i] as f64 - c.center()[i]).abs())
                        + 1.)
            })
            .sum::<f64>();
        Ok([self.camera.right(), self.camera.up()]
            .into_iter()
            .zip(self.half)
            .all(|(axis, half)| {
                let extent = (dot(axis, c.right()).abs() * f64::from(view.internal_width())
                    + dot(axis, c.up()).abs() * f64::from(view.internal_height()))
                    * 0.5
                    / c.scale();
                dot(delta, axis).abs() + extent + dot(axis, c.forward()).abs() * depth <= half
            }))
    }
}

impl NavigationScene<'_> {
    /// Build complete near-view geometry off the window thread. None means
    /// the bounded index could not represent this view.
    pub fn detail(
        &self,
        view: &RenderOptions,
    ) -> Result<Option<NavigationDetail<'_>>, RenderError> {
        let Content::Blocks(snapshot, ..) = &self.content else {
            return Ok(None);
        };
        let camera = Camera::new(&self.render_bounds(), view)?;
        if camera.scale() < 2. || self.scene.bounds.size().iter().any(|&n| n > 65536) {
            return Ok(None);
        }
        let focus = Focus::new(camera, view);
        let Some((grid, complete)) =
            PageResidencySession::focused(&self.limits, self.scene, snapshot, view, &focus)?
        else {
            return Ok(None);
        };
        Ok(Some(NavigationDetail {
            grid,
            focus: (!complete).then_some(focus),
        }))
    }
}

pub struct NavigationDetail<'a> {
    grid: super::super::residency::FocusedGrid<'a>,
    focus: Option<Focus>,
}

impl<'a> NavigationSession<'a> {
    pub fn needs_detail(&self, view: &RenderOptions) -> Result<bool, RenderError> {
        Ok(self.is_overview() && Camera::new(&self.bounds, view)?.scale() >= 2.)
    }

    pub fn accept_detail(
        &mut self,
        detail: NavigationDetail<'a>,
        view: &RenderOptions,
    ) -> Result<bool, RenderError> {
        if !self.needs_detail(view)?
            || matches!(&detail.focus, Some(focus) if !focus.covers(self.bounds, view)?)
            || !self.rays.install_detail(detail.grid)
        {
            return Ok(false);
        }
        self.focus = detail.focus;
        Ok(true)
    }

    pub(super) fn select(&mut self, view: &RenderOptions) -> Result<(), RenderError> {
        if self.rays.has_overview()
            && (Camera::new(&self.bounds, view)?.scale() < 2.
                || matches!(&self.focus, Some(focus) if !focus.covers(self.bounds, view)?))
        {
            self.rays.restore_overview();
            self.focus = None;
        }
        Ok(())
    }
}
