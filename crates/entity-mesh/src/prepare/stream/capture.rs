use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Default)]
struct CapturedFaces<C> {
    runs: Vec<([i32; 3], C)>,
    count: u64,
}

impl<'a> PreparedSceneStream<'a> {
    /// Prepare a replayable stream and try to capture its supplemental faces
    /// during the parallel report pass. `emit` runs concurrently with separate
    /// accumulators for consecutive faces on each page. `merge` receives runs
    /// serially in source order; a page can occur in multiple runs.
    ///
    /// Only a `true` result covers the entire supplement. Discard partial output
    /// on error or `false` (including serial preparation, unsupported geometry,
    /// or either callback declining a face or run). Preparation and replay keep
    /// their usual quotas and diagnostics regardless of capture.
    pub fn prepare_with_faces<C: Default + Send>(
        scene: &'a Scene,
        materials: Option<&MaterialSet>,
        limits: &MeshLimits,
        options: ScenePreparationOptions,
        emit: impl Fn(&mut C, [i32; 3], &EntityQuad) -> bool + Sync,
        mut merge: impl FnMut([i32; 3], C) -> bool,
    ) -> Result<(Self, bool), ScenePreparationError> {
        // Workers only share cancellation. The ordered join publishes each
        // group's accumulators before the caller can see any of them.
        let active = AtomicBool::new(true);
        let mut captured = 0;
        let stream = prepare_stream::<true, CapturedFaces<C>>(
            Source::Borrowed(scene),
            materials,
            limits,
            options,
            |_| {},
            |group, origin, quad| {
                if !active.load(Ordering::Relaxed) {
                    return;
                }
                let Some(quad) = quad else {
                    active.store(false, Ordering::Relaxed);
                    return;
                };
                if group.runs.last().is_none_or(|(page, _)| *page != origin) {
                    group.runs.push((origin, C::default()));
                }
                if emit(&mut group.runs.last_mut().unwrap().1, origin, quad) {
                    group.count += 1;
                } else {
                    active.store(false, Ordering::Relaxed);
                }
            },
            |group| {
                if !active.load(Ordering::Relaxed) {
                    return;
                }
                for (origin, run) in group.runs {
                    if !merge(origin, run) {
                        active.store(false, Ordering::Relaxed);
                        return;
                    }
                }
                captured += group.count;
            },
        )?;
        // Details can contribute just diagnostics. Only extra geometry emitted
        // outside the record visitor makes this capture incomplete.
        let complete =
            active.into_inner() && captured != 0 && captured == stream.report.entities.quads;
        Ok((stream, complete))
    }
}
