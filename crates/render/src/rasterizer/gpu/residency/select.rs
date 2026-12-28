//! Page selection for the residency session: which pages the camera
//! wants, in what order to load them, and which the occlusion search
//! rejected. Pure CPU; no device.
//!
//! The selection depends on the derived `Camera` and on whether the
//! camera is auto-fit, and on nothing that changes between frames: the
//! page graph, the drawable set, the page list, and the bounds are fixed
//! for the session's life. The per-frame `camera_target` reaches the
//! selection only through `camera.center`, which is the target when one
//! is given and the scene centre otherwise. So the selection can be
//! cached against `(Camera, auto_fit)` and reused while the camera
//! holds still, which on the Forbidden City world is 2,800 ms a frame
//! of work that produced the same answer every time.
//!
//! A cached selection carries the membership set beside the ordered
//! vector, because the stale scan in `prepare_pages` needs it and
//! rebuilding it from 244,721 keys would have put the cached path's
//! floor far above the frame budget.

use super::cull::{self, PageCull, PageGraph};
use super::residency_encode::page_visible;
use crate::Camera;
use blockscope_scene::Bounds;
use std::collections::BTreeSet;
use std::sync::Arc;

/// Everything the selection reads that is fixed for the session.
pub(super) struct SelectionInputs<'a> {
    pub(super) page_graph: &'a PageGraph,
    /// Drawable pages by page index.
    pub(super) drawable: &'a BTreeSet<[i32; 3]>,
    pub(super) bounds: &'a Bounds,
    pub(super) width: u32,
    pub(super) height: u32,
}

/// One frame's selection: the wanted pages in load order, their
/// membership set, and the cull the search produced.
#[derive(Debug, Clone)]
pub(super) struct Selection {
    pub(super) desired: Arc<Vec<[i32; 3]>>,
    pub(super) desired_set: Arc<BTreeSet<[i32; 3]>>,
    pub(super) cull: Arc<PageCull>,
}

impl Selection {
    /// Rank the drawable pages the viewport and occlusion search kept.
    pub(super) fn compute(camera: &Camera, auto_fit: bool, inputs: &SelectionInputs<'_>) -> Self {
        // The pages are ranked by distance to the camera's centre: the
        // explicit target when one was given, the scene centre when the
        // camera is auto-fit.
        let target = camera.center();
        // An intersects-viewport test on the page box with a margin for
        // overhanging geometry, keyed by page index like the graph. The
        // margin only widens the test, which is what the search needs: it
        // must see every page a visible ray passes through, air included.
        let intersects_viewport = |page: [i32; 3]| {
            page_visible(cull::page_origin(page), camera, inputs.width, inputs.height)
        };
        let cull = cull::page_cull(
            inputs.page_graph,
            camera,
            target,
            inputs.bounds,
            auto_fit,
            inputs.drawable,
            &intersects_viewport,
        );
        let mut candidates: Vec<([i32; 3], f64)> = cull
            .visible
            .iter()
            .copied()
            .map(cull::page_origin)
            .map(|origin| {
                let center = [
                    origin[0] as f64 + 8.0,
                    origin[1] as f64 + 8.0,
                    origin[2] as f64 + 8.0,
                ];
                let dx = center[0] - target[0];
                let dy = center[1] - target[1];
                let dz = center[2] - target[2];
                (origin, dx * dx + dy * dy + dz * dz)
            })
            .collect();
        candidates.sort_by(|left, right| {
            left.1
                .total_cmp(&right.1)
                .then_with(|| left.0.cmp(&right.0))
        });
        let desired: Vec<[i32; 3]> = candidates.into_iter().map(|(origin, _)| origin).collect();
        // Both the vector and the set hold page origins: `pages` is keyed
        // by origin and the stale scan looks origins up in the set. The
        // vector is in distance order and the set in origin order, so
        // this is a sort plus a bulk build, not a no-op; it runs only on
        // a miss.
        let desired_set = BTreeSet::from_iter(desired.iter().copied());
        Self {
            desired: Arc::new(desired),
            desired_set: Arc::new(desired_set),
            cull: Arc::new(cull),
        }
    }
}

/// A one-entry cache of the last selection, keyed on the camera it was
/// computed for and the auto-fit flag.
///
/// The key is complete because every other input is fixed for the
/// session: the graph, the drawable set, the page list, the bounds, and
/// the output size, the last of which `draw_frame` already pins. The
/// per-frame `camera_target` reaches the selection only through
/// `camera.center` and the flag, so a changed target is a changed key.
///
/// A moving camera can also reuse a complete exterior view about the same target.
#[derive(Debug, Default)]
pub(super) struct SelectionCache {
    last: Option<(Camera, bool, Selection)>,
    whole_view: bool,
    /// Frames since the session opened on which the selection was
    /// recomputed.
    recomputes: u64,
}

impl SelectionCache {
    pub(super) fn new() -> Self {
        Self::default()
    }

    /// The selection for `camera`: the cached one when the camera and
    /// the flag match, a fresh one otherwise. A hit clones three `Arc`s.
    pub(super) fn select(
        &mut self,
        camera: &Camera,
        auto_fit: bool,
        inputs: &SelectionInputs<'_>,
    ) -> Selection {
        if let Some((last_camera, last_auto_fit, selection)) = &self.last
            && last_camera == camera
            && *last_auto_fit == auto_fit
        {
            return selection.clone();
        }
        // With every search cell on screen the one-page air shell connects all
        // entry faces. An orbit about the same target changes neither the
        // reachable set nor the distance order, unless the camera seeds an
        // occupied interior cell.
        let whole_view = inputs
            .page_graph
            .entirely_in_view(camera, inputs.width, inputs.height)
            && (auto_fit
                || !inputs.page_graph.is_occupied(cull::camera_page(
                    camera.center(),
                    camera.forward(),
                    cull::depth_span(inputs.bounds, camera) * 0.5 + 16.0,
                )));
        if let Some((previous, fit, selection)) = &mut self.last
            && *fit == auto_fit
            && previous.center() == camera.center()
        {
            // Auto-fit never searches through air. When the shell is clipped,
            // the same per-page test suffices to prove a full drawable view.
            let all_drawable = || {
                auto_fit
                    && selection.desired.len() == inputs.drawable.len()
                    && inputs.drawable.iter().all(|&page| {
                        page_visible(cull::page_origin(page), camera, inputs.width, inputs.height)
                    })
            };
            if (whole_view && self.whole_view) || all_drawable() {
                self.whole_view = whole_view;
                *previous = camera.clone();
                return selection.clone();
            }
        }
        let selection = Selection::compute(camera, auto_fit, inputs);
        self.whole_view = whole_view;
        self.last = Some((camera.clone(), auto_fit, selection.clone()));
        self.recomputes += 1;
        selection
    }

    pub(super) fn recomputes(&self) -> u64 {
        self.recomputes
    }
}

#[cfg(test)]
mod tests {
    use super::{Selection, SelectionCache, SelectionInputs};
    use crate::{Camera, RenderOptions};
    use blockscope_mesh::{ColorBlockCatalog, MeshBuildOptions, MeshLimits, PageMesher};
    use blockscope_scene::{BlockStateKey, Bounds, PackedIndices, Region, Scene, SceneMetadata};
    use std::collections::BTreeSet;

    use super::super::cull::PageGraph;
    use std::sync::Arc;

    /// A 5x5x5-page scene: a solid shell one page thick around a
    /// furnished cavity whose every page has geometry, so the occlusion
    /// search has something to reject that is also drawable. Mirrors
    /// `sealed_cavity_scene` from the GPU tests. Around it, 24 single
    /// blocks one page apart along x, each alone in its page.
    fn scene() -> Scene {
        let mut regions = Vec::new();
        for index in 0..24 {
            regions.push(Region {
                name: format!("page-{index}"),
                origin: [16 * index, 0, 0],
                size: [1, 1, 1],
                data_version: 3700,
                palette: vec![
                    BlockStateKey::simple("minecraft:air"),
                    BlockStateKey::simple("minecraft:stone"),
                ],
                states: PackedIndices::from_values(1, &[1]).unwrap(),
                block_entities: Vec::new(),
                entities: Vec::new(),
                pending_block_tick_count: 0,
                pending_fluid_tick_count: 0,
            });
        }
        let size = 80u32;
        let mut values = Vec::with_capacity((size * size * size) as usize);
        for y in 0..size {
            for z in 0..size {
                for x in 0..size {
                    let page = [x / 16, y / 16, z / 16];
                    let shell = page.iter().any(|value| *value == 0 || *value == 4);
                    let furnished = x % 16 < 2 && y % 16 < 2 && z % 16 < 2;
                    values.push(u32::from(shell || furnished));
                }
            }
        }
        regions.push(Region {
            name: "cavity".to_string(),
            origin: [0, 64, 0],
            size: [size; 3],
            data_version: 3700,
            palette: vec![
                BlockStateKey::simple("minecraft:air"),
                BlockStateKey::simple("minecraft:stone"),
            ],
            states: PackedIndices::from_values(1, &values).unwrap(),
            block_entities: Vec::new(),
            entities: Vec::new(),
            pending_block_tick_count: 0,
            pending_fluid_tick_count: 0,
        });
        Scene::new(SceneMetadata::default(), regions, Vec::new()).unwrap()
    }

    struct Fixture {
        _scene: Scene,
        graph: PageGraph,
        drawable: BTreeSet<[i32; 3]>,
        all_pages: Vec<[i32; 3]>,
        bounds: Bounds,
    }

    fn fixture() -> Fixture {
        let scene = scene();
        let catalog = ColorBlockCatalog::default();
        let mesher = PageMesher::new(
            &scene,
            &catalog,
            &MeshLimits::default(),
            MeshBuildOptions::default(),
        )
        .unwrap();
        let all_pages: Vec<[i32; 3]> = mesher.page_origins().collect();
        let drawable: BTreeSet<[i32; 3]> = all_pages
            .iter()
            .map(|origin| super::cull::page_of(origin.map(i64::from)))
            .collect();
        let graph = PageGraph::new(&scene, super::cull::opaque_full_cube_predicate());
        let bounds = scene.bounds;
        Fixture {
            _scene: scene,
            graph,
            drawable,
            all_pages,
            bounds,
        }
    }

    /// What the reference returns: the wanted vector, the cull's frustum
    /// and visible sets, and its total.
    type Reference = (Vec<[i32; 3]>, BTreeSet<[i32; 3]>, BTreeSet<[i32; 3]>, u64);

    /// The former body of `desired_pages`, verbatim, as the reference
    /// the moved code must agree with. Reads the target from
    /// `camera_target` the way the old code did, so the move to
    /// `camera.center` is under test too.
    #[allow(clippy::too_many_arguments)]
    fn reference(
        f: &Fixture,
        camera: &Camera,
        camera_target: Option<[f64; 3]>,
        auto_fit: bool,
        width: u32,
        height: u32,
    ) -> Reference {
        let target = camera_target.unwrap_or([
            (f.bounds.min[0] as f64 + f.bounds.max_exclusive[0] as f64) * 0.5,
            (f.bounds.min[1] as f64 + f.bounds.max_exclusive[1] as f64) * 0.5,
            (f.bounds.min[2] as f64 + f.bounds.max_exclusive[2] as f64) * 0.5,
        ]);
        let intersects_viewport = |page: [i32; 3]| {
            super::page_visible(super::cull::page_origin(page), camera, width, height)
        };
        let cull = super::cull::page_cull(
            &f.graph,
            camera,
            target,
            &f.bounds,
            auto_fit,
            &f.drawable,
            &intersects_viewport,
        );
        let mut candidates: Vec<([i32; 3], f64)> = f
            .all_pages
            .iter()
            .copied()
            .filter(|origin| {
                let page = super::cull::page_of(origin.map(i64::from));
                intersects_viewport(page) && !cull.is_occluded(page)
            })
            .map(|origin| {
                let center = [
                    origin[0] as f64 + 8.0,
                    origin[1] as f64 + 8.0,
                    origin[2] as f64 + 8.0,
                ];
                let dx = center[0] - target[0];
                let dy = center[1] - target[1];
                let dz = center[2] - target[2];
                (origin, dx * dx + dy * dy + dz * dz)
            })
            .collect();
        candidates.sort_by(|left, right| {
            left.1
                .total_cmp(&right.1)
                .then_with(|| left.0.cmp(&right.0))
        });
        (
            candidates.into_iter().map(|(origin, _)| origin).collect(),
            cull.frustum.clone(),
            cull.visible.clone(),
            cull.total,
        )
    }

    fn inputs<'a>(f: &'a Fixture, width: u32, height: u32) -> SelectionInputs<'a> {
        SelectionInputs {
            page_graph: &f.graph,
            drawable: &f.drawable,
            bounds: &f.bounds,
            width,
            height,
        }
    }

    fn make_camera(f: &Fixture, options: &RenderOptions) -> Camera {
        Camera::new(&f.bounds, options).unwrap()
    }

    #[test]
    fn compute_matches_the_former_body_on_an_auto_fit_camera() {
        let f = fixture();
        let options = RenderOptions {
            width: 160,
            height: 160,
            supersample: 1,
            sphere_fit: true,
            ..Default::default()
        };
        let camera = make_camera(&f, &options);
        let selection = Selection::compute(&camera, true, &inputs(&f, 160, 160));
        let (desired, frustum, visible, total) = reference(&f, &camera, None, true, 160, 160);
        assert_eq!(*selection.desired, desired);
        assert_eq!(selection.cull.frustum, frustum);
        assert_eq!(selection.cull.visible, visible);
        assert_eq!(selection.cull.total, total);
    }

    #[test]
    fn compute_matches_the_former_body_on_a_targeted_camera() {
        // A target away from the scene centre, so ranking by
        // `camera.center` and ranking by `camera_target` are the same
        // claim under test rather than a coincidence.
        let f = fixture();
        let options = RenderOptions {
            width: 160,
            height: 160,
            supersample: 1,
            sphere_fit: true,
            camera_target: Some([400.0, 0.0, 0.0]),
            camera_zoom: Some(2.0),
            ..Default::default()
        };
        let camera = make_camera(&f, &options);
        let selection = Selection::compute(&camera, false, &inputs(&f, 160, 160));
        let (desired, frustum, visible, total) =
            reference(&f, &camera, Some([400.0, 0.0, 0.0]), false, 160, 160);
        assert_eq!(*selection.desired, desired);
        assert_eq!(selection.cull.frustum, frustum);
        assert_eq!(selection.cull.visible, visible);
        assert_eq!(selection.cull.total, total);
        // The target moved the ranking: the first page is not the one
        // the auto-fit camera would load first.
        let auto = RenderOptions {
            width: 160,
            height: 160,
            supersample: 1,
            sphere_fit: true,
            ..Default::default()
        };
        let auto_camera = make_camera(&f, &auto);
        let auto_selection = Selection::compute(&auto_camera, true, &inputs(&f, 160, 160));
        assert_ne!(selection.desired[0], auto_selection.desired[0]);
    }

    #[test]
    fn compute_finds_the_cavity_interior_through_the_graph() {
        // The cavity pages have geometry but cannot be seen from outside,
        // so a camera onto the cavity must not want them. This pins that
        // the move kept the occlusion search wired. The shell pages stay
        // wanted: they are what the camera sees.
        let f = fixture();
        let options = RenderOptions {
            width: 160,
            height: 160,
            supersample: 1,
            sphere_fit: true,
            camera_target: Some([40.0, 104.0, 40.0]),
            camera_zoom: Some(1.0),
            ..Default::default()
        };
        let camera = make_camera(&f, &options);
        let selection = Selection::compute(&camera, false, &inputs(&f, 160, 160));
        let frustum = selection.cull.frustum.len();
        let rejected = frustum - selection.cull.visible.len();
        assert!(frustum >= 125, "the whole cavity is in view: {frustum}");
        assert!(
            rejected >= 27,
            "the furnished interior is behind the shell: {rejected}"
        );
        // No wanted page is one the search rejected.
        for origin in selection.desired.iter() {
            let page = super::cull::page_of(origin.map(i64::from));
            assert!(
                !selection.cull.is_occluded(page),
                "an occluded page {page:?} was wanted"
            );
        }
        // The rejected pages are drawable, so leaving them out is a
        // strict reduction of the drawable set.
        assert!(
            selection.desired.len() < f.all_pages.len(),
            "the selection must be smaller than the drawable set"
        );
    }

    #[test]
    fn the_set_holds_exactly_the_vector_once_each() {
        // `pages` is keyed by page origin and the stale scan looks origins
        // up in the set, so the set holds origins, one per vector entry.
        let f = fixture();
        for (target, zoom) in [(None, None), (Some([400.0, 0.0, 0.0]), Some(2.0))] {
            let options = RenderOptions {
                width: 160,
                height: 160,
                supersample: 1,
                sphere_fit: true,
                camera_target: target,
                camera_zoom: zoom,
                ..Default::default()
            };
            let camera = make_camera(&f, &options);
            let selection = Selection::compute(&camera, target.is_none(), &inputs(&f, 160, 160));
            let from_vector: BTreeSet<[i32; 3]> = selection.desired.iter().copied().collect();
            assert_eq!(*selection.desired_set, from_vector);
            assert_eq!(selection.desired_set.len(), selection.desired.len());
        }
    }

    /// A camera from the fixture at `target` and `zoom`; `None` for
    /// both is auto-fit.
    fn options_at(target: Option<[f64; 3]>, zoom: Option<f64>, yaw: f32) -> RenderOptions {
        RenderOptions {
            width: 160,
            height: 160,
            supersample: 1,
            sphere_fit: true,
            camera_target: target,
            camera_zoom: zoom,
            yaw,
            ..Default::default()
        }
    }

    #[test]
    fn the_same_camera_twice_is_a_hit_that_shares_the_arc() {
        let f = fixture();
        let mut cache = SelectionCache::new();
        let camera = make_camera(&f, &options_at(None, None, 0.0));
        let first = cache.select(&camera, true, &inputs(&f, 160, 160));
        let second = cache.select(&camera, true, &inputs(&f, 160, 160));
        assert_eq!(cache.recomputes(), 1);
        assert!(Arc::ptr_eq(&first.desired, &second.desired));
        assert!(Arc::ptr_eq(&first.desired_set, &second.desired_set));
        assert!(Arc::ptr_eq(&first.cull, &second.cull));
    }

    #[test]
    fn a_hit_does_not_consult_the_inputs() {
        // The key-completeness argument is that every input is fixed for
        // the session (see `SelectionInputs`). What this test adds is the
        // other half: on a hit the cache returns without reading them, so
        // a fixed input can never be stale. It passes a second set of
        // inputs from the same fixture and asserts the first's `Arc`s
        // come back.
        let f = fixture();
        let mut cache = SelectionCache::new();
        let camera = make_camera(&f, &options_at(None, None, 0.0));
        let first = cache.select(&camera, true, &inputs(&f, 160, 160));
        let again = inputs(&f, 160, 160);
        let second = cache.select(&camera, true, &again);
        assert!(Arc::ptr_eq(&first.desired, &second.desired));
        assert_eq!(cache.recomputes(), 1);
    }

    #[test]
    fn a_yaw_change_of_one_degree_is_a_miss() {
        let f = fixture();
        let mut cache = SelectionCache::new();
        let a = make_camera(&f, &options_at(Some([100.0, 0.0, 0.0]), Some(2.0), 0.0));
        let b = make_camera(&f, &options_at(Some([100.0, 0.0, 0.0]), Some(2.0), 1.0));
        cache.select(&a, false, &inputs(&f, 160, 160));
        cache.select(&b, false, &inputs(&f, 160, 160));
        assert_eq!(cache.recomputes(), 2);
    }

    #[test]
    fn a_zoom_change_of_a_thousandth_is_a_miss() {
        let f = fixture();
        let mut cache = SelectionCache::new();
        let a = make_camera(&f, &options_at(Some([100.0, 0.0, 0.0]), Some(2.0), 0.0));
        let b = make_camera(&f, &options_at(Some([100.0, 0.0, 0.0]), Some(2.001), 0.0));
        cache.select(&a, false, &inputs(&f, 160, 160));
        cache.select(&b, false, &inputs(&f, 160, 160));
        assert_eq!(cache.recomputes(), 2);
    }

    #[test]
    fn orbit_reuses_the_selection_when_the_whole_search_volume_fits() {
        let f = fixture();
        let mut cache = SelectionCache::new();
        let inputs = inputs(&f, 160, 160);
        for yaw in [0.0, 25.0, 91.0, 180.0] {
            let camera = make_camera(&f, &options_at(None, Some(0.4), yaw));
            let cached = cache.select(&camera, false, &inputs);
            let exact = Selection::compute(&camera, false, &inputs);
            assert_eq!(cached.desired, exact.desired);
            assert_eq!(cache.recomputes(), 1);
        }
    }

    #[test]
    fn tight_auto_fit_orbit_keeps_drawable_pages_but_does_not_hide_a_later_crop() {
        let f = fixture();
        let inputs = inputs(&f, 160, 160);
        let mut cache = SelectionCache::new();
        let mut options = RenderOptions {
            sphere_fit: false,
            padding: 0.0,
            ..options_at(None, None, 0.0)
        };
        for yaw in [0., 35., 92., 175.] {
            options.yaw = yaw;
            let camera = make_camera(&f, &options);
            let selected = cache.select(&camera, true, &inputs);
            let exact = Selection::compute(&camera, true, &inputs);
            assert_eq!(selected.desired, exact.desired);
            assert_eq!(selected.cull.visible, exact.cull.visible);
            assert_eq!(selected.cull.frustum, f.drawable);
        }
        assert_eq!(cache.recomputes(), 1);
        options.camera_zoom = Some(8.);
        let camera = make_camera(&f, &options);
        let cropped = cache.select(&camera, false, &inputs);
        assert!(cropped.desired.len() < f.drawable.len());
        assert_eq!(
            cropped.desired,
            Selection::compute(&camera, false, &inputs).desired
        );
    }

    #[test]
    fn a_target_at_the_scene_centre_against_none_is_the_same_camera_and_a_miss() {
        // `camera_target: Some(centre)` and `None` give the same camera;
        // only the auto-fit flag separates them, and it must.
        let f = fixture();
        let centre = [
            (f.bounds.min[0] as f64 + f.bounds.max_exclusive[0] as f64) * 0.5,
            (f.bounds.min[1] as f64 + f.bounds.max_exclusive[1] as f64) * 0.5,
            (f.bounds.min[2] as f64 + f.bounds.max_exclusive[2] as f64) * 0.5,
        ];
        let mut cache = SelectionCache::new();
        let none = make_camera(&f, &options_at(None, None, 0.0));
        let some = make_camera(&f, &options_at(Some(centre), None, 0.0));
        assert_eq!(
            none, some,
            "the cameras must be equal for this test to mean anything"
        );
        cache.select(&none, true, &inputs(&f, 160, 160));
        cache.select(&some, false, &inputs(&f, 160, 160));
        assert_eq!(
            cache.recomputes(),
            2,
            "the flag alone must force a recompute"
        );
    }

    #[test]
    fn a_target_elsewhere_is_a_different_camera_and_a_miss() {
        let f = fixture();
        let mut cache = SelectionCache::new();
        let a = make_camera(&f, &options_at(Some([100.0, 0.0, 0.0]), Some(1.0), 0.0));
        let b = make_camera(&f, &options_at(Some([200.0, 0.0, 0.0]), Some(1.0), 0.0));
        assert_ne!(a, b);
        cache.select(&a, false, &inputs(&f, 160, 160));
        cache.select(&b, false, &inputs(&f, 160, 160));
        assert_eq!(cache.recomputes(), 2);
    }

    #[test]
    fn a_camera_back_to_a_previous_view_recomputes_and_agrees() {
        // A, B, A: the second A recomputes, because the one-entry cache
        // held B. The recomputed selection equals the first A's, which is
        // what makes a one-entry cache safe where a stale multi-entry one
        // would not be.
        let f = fixture();
        let mut cache = SelectionCache::new();
        let a = make_camera(&f, &options_at(Some([100.0, 0.0, 0.0]), Some(2.0), 0.0));
        let b = make_camera(&f, &options_at(Some([100.0, 0.0, 0.0]), Some(2.0), 45.0));
        let a1 = cache.select(&a, false, &inputs(&f, 160, 160));
        let _b = cache.select(&b, false, &inputs(&f, 160, 160));
        let a2 = cache.select(&a, false, &inputs(&f, 160, 160));
        assert_eq!(cache.recomputes(), 3);
        assert!(
            !Arc::ptr_eq(&a1.desired, &a2.desired),
            "recomputed, not served from the first A"
        );
        assert_eq!(a1.desired, a2.desired, "and the same answer");
        assert_eq!(a1.cull.visible, a2.cull.visible);
    }
}
