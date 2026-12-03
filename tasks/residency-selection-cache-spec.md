# Spec: Residency Selection Cache

**Status:** draft for review, revised 2026-12-03 after review
**Date:** 2026-12-03
**Parent:** `tasks/interactive-framerate-layers-spec.md`, "Layer 3: Residency".
Follows `tasks/residency-host-cache-spec.md`.

## Objective

`PageResidencySession::desired_pages` runs on every frame: a viewport
test over every drawable page, the occlusion search over the page graph,
and a distance sort of every page that passes. On `000001` (2,744 pages)
that is inside the frame's CPU time and was never measured. On the
Forbidden City world (729,088 pages, 253,382 drawable) it is **2,800 ms
per frame**, 99 percent of the frame, and on a still camera the answer
is the same every frame (`docs/performance-interactive.md`, "First
residency run").

Keep the selection from the last frame and reuse it while the camera
is unchanged, and stop rebuilding the per-frame structures that are
derived from it. Recompute when the camera changes.

Who benefits: any session on a scene with tens of thousands of pages or
more, which is every real world.

Success looks like: on the Forbidden City world a still camera's
selection-side work drops from 2,800 ms to under 1 ms after the first
frame; the first frame is unchanged; the image is byte-identical at
every tested camera; a camera move recomputes and produces the same
selection the uncached path would.

## Decisions (2026-12-03, from review)

- **One entry, keyed on the derived `Camera` plus the auto-fit flag.**
  `Camera` holds `center`, `right`, `up`, `forward`, `scale`, `width`,
  `height`, which is exactly what `desired_pages` consumes; keying on
  the raw `RenderOptions` would have to enumerate ten fields and would
  still miss one. `auto_fit` is kept beside it because it decides
  whether the occlusion search runs and is not recoverable from the
  camera: `camera_target: Some(scene centre)` and `None` give the same
  camera and different auto-fit.
- **Exact comparison, no epsilon.** A false hit would draw the wrong
  pages; a false miss costs only the recompute the old path paid.
- **The cached entry carries everything derived from the selection**:
  the ordered page vector, the membership set, and the cull. Rebuilding
  the membership set from the vector is a 244,721-key sort per frame on
  the Forbidden City world, which would have put the cached path's
  floor three orders of magnitude above the criterion.
- **`Arc` for all three, so a hit clones no bytes.** `PageCull` is
  `Debug, Clone, Default` over `BTreeSet<[i32; 3]>`, which is already
  `Send + Sync`; wrapping it in `Arc` needs no change to `cull.rs`.
- **`desired_pages` and the cache live in a new `residency_select.rs`.**
  Pure CPU: the graph, the drawable set, the page list, the bounds, the
  camera, and the auto-fit flag need no device. `residency.rs` is 1,151
  lines against the 800-line rule in `AGENTS.md`; this takes the
  selection out of it rather than adding to it.
- **`selectionRecomputes` is a session counter**, like `loadedPages`:
  the number of frames since the session opened on which the selection
  was recomputed. "N after N moving frames" means it reads N after N
  such frames since open, not per frame.

## Scope

### `residency_select.rs` (new)

- `pub(super) struct Selection { desired: Arc<Vec<[i32; 3]>>, desired_set: Arc<BTreeSet<[i32; 3]>>, cull: Arc<PageCull> }`.
- `pub(super) struct SelectionCache { last: Option<(Camera, bool, Selection)>, recomputes: u64 }`
  with `fn select(&mut self, camera: &Camera, auto_fit: bool, inputs: &SelectionInputs<'_>) -> Selection`
  where `SelectionInputs` borrows `page_graph`, `drawable`, `all_pages`,
  `bounds`, `width`, `height`, and `camera_target`. A hit returns a
  clone of the three `Arc`s; a miss runs the former body of
  `desired_pages` (unchanged), builds the set in the same pass, stores,
  and counts.
- The membership set is built from the ordered vector with
  `BTreeSet::from_iter`: a sort plus a bulk build, cheaper than n
  inserts, and only on a miss. Both hold page origins, because
  `pages` is keyed by origin and the stale scan looks origins up in
  the set; the vector is in distance order and the set in origin
  order, so the sort is a full n log n, not a no-op.
- `desired_pages`'s body moves here verbatim apart from building the
  set; the viewport test, the occlusion search, and the sort are not
  changed by this slice.

### `residency.rs`

- `Camera` derives `PartialEq` (in `camera.rs`). Nothing in the
  repository compares cameras today, so the derive changes no behaviour.
- New fields: `selection: SelectionCache`, `page_cull: Option<Arc<PageCull>>`
  (was `Option<PageCull>`). `draw_frame` reads it through `as_ref()`
  and `deref`, unchanged otherwise. `page_cull` is a second handle to
  data the cache already holds; it stays because `draw_frame` reads the
  three page counters while `selection` is not borrowed, and routing
  them through the cache would couple the frame's statistics to the
  cache's interior. One refcount bump per frame.
- `prepare_pages` takes `selection = self.selection.select(..)`, stores
  `self.page_cull = Some(selection.cull.clone())`, and uses
  `selection.desired_set` for the stale scan. The scan is
  O(resident * log n) with no allocation.
- `missing_pages` is maintained incrementally under one invariant that
  holds on every frame, recomputed or cached:
  `missing = desired.len() - resident_desired - loaded_this_frame`,
  where `resident_desired` is counted in the stale scan before the load
  loop and `loaded_this_frame` is the loop's existing counter. Eviction
  never enters it because a page is evicted only when it is not
  desired. The 244,721 `BTreeMap` lookups at the end of
  `prepare_pages` are removed. The first frame of a 100-page scene that
  converges must report 0, which the bench's stall detection and six
  existing assertions depend on.
- `select_us` measures the whole selection side of the frame: the cache
  consult or recompute, the stale scan, and eviction. It excludes mesh,
  upload, and the uniform rebuild, which `mesh_us` and `upload_us`
  already cover. The bench prints it per frame in its trace and as the
  last frame's value in its summary.
- The load loop's scan over `desired` (which stops at `pages_per_frame`
  or when the budget is full) is unchanged. On a converged still camera
  it walks `desired` once checking `pages.contains_key`; on the
  Forbidden City world that is 244,721 lookups into a map of 192 to
  3,840 entries, estimated at 5 to 12 ms. It is outside the `select_us`
  window: the loop runs after the measurement is taken. If the bench
  shows any part of a converged still frame above 1 ms with mesh and
  upload at zero, the scan is that part and gets its own small slice:
  skip it when the selection was a hit and the resident set did not
  change. Recorded in `todo.md`.

### Statistics

- `RenderStatistics` gains `selection_recomputes` (serde default,
  printed as `selectionRecomputes`), a session counter.
- `residency_select_us` keeps its name and now reports the cached path
  honestly: the consult plus an O(resident) stale scan, about 0.2 ms at
  3,840 resident pages on the Forbidden City world.

### Non-goals

- Making the recompute cheaper. The three viewport tests per page and
  the full sort are still there on a camera move; a separate slice
  collapses the tests into one and buckets by distance. This slice only
  removes the recompute and the derived rebuilds when the camera did
  not move.
- The load loop's scan (above): measured first, changed in a follow-up
  if the measurement says so.
- Caching across cameras. A pan hits a new camera every frame, so a
  one-entry cache and an LRU behave the same there.
- The boot cost (31 s before the first frame). Its own item in
  `todo.md`.

## Commands

```bash
cargo test -p blockscope-render --features gpu --lib residency_select
cargo test -p blockscope-render --features gpu --lib camera
cargo test -p blockscope-render --features gpu --test gpu gpu_page_residency
cargo test -p blockscope-render --features gpu --test gpu
cargo fmt --all --check
cargo clippy --workspace --all-targets --features blockscope-render/gpu,blockscope-cli/gpu -- -D warnings
cargo run --release -p blockscope-cli --features gpu --example page_residency_bench -- \
  C:/Users/weizh/AppData/Local/Temp/opencode/gugong.litematic \
  D:/vscodeProj/Blockscope/fixtures/private/texture/26.2-Fabric.jar 1280 720 1 512 6
```

Every new test is named so one of the first three commands reaches it:
unit tests under `residency_select::tests::*` and `camera::tests::*`,
GPU tests with the `gpu_page_residency_selection_` prefix. The bench
command is the same one for the before and after rows: 6 frames, zoom 1,
512 MB, on the same copy of the world. The "before" row is taken on the
commit before this slice with that command, not reused from the 201 s
run in the doc.

## Project Structure

```
crates/render/src/rasterizer/gpu/residency_select.rs  new: Selection, SelectionCache, the moved desired_pages; unit tests without a device
crates/render/src/rasterizer/gpu/mod.rs                mod residency_select; alongside the other gpu modules
crates/render/src/camera.rs                           derive PartialEq; equality unit test
crates/render/src/rasterizer/gpu/residency.rs         selection field, Arc<PageCull>, incremental missing, select_us window
crates/render/src/rasterizer.rs                       selectionRecomputes on RenderStatistics
crates/render/tests/gpu.rs                            gpu_page_residency_selection_* tests: counters and parity
crates/cli/examples/page_residency_bench.rs           print residencySelectUs and selectionRecomputes
docs/performance-interactive.md                       "Selection cache" row on the Forbidden City world, before and after
tasks/todo.md
```

`cull.rs` is not touched.

## Code Style

Rust, `rustfmt`, 4 spaces, max width 100. `//` comments explain intent.

```rust
// Example: the consult.
pub(super) fn select(&mut self, camera: &Camera, auto_fit: bool, inputs: SelectionInputs<'_>) -> Selection {
    if let Some((last_camera, last_auto_fit, selection)) = &self.last
        && last_camera == camera
        && *last_auto_fit == auto_fit
    {
        return selection.clone();
    }
    let selection = Selection::compute(camera, auto_fit, &inputs);
    self.last = Some((camera.clone(), auto_fit, selection.clone()));
    self.recomputes += 1;
    selection
}
```

## Testing Strategy

Unit tests in `residency_select.rs`, no device, built on a small
synthetic `Scene` (one region, a few dozen pages) so the graph and the
drawable set are real:

- **Equivalence**: for three cameras (auto-fit, zoomed, zoomed onto a
  target), `Selection::compute` returns the same `desired` order, the
  same `cull.frustum` and `cull.visible`, and a `desired_set` equal to
  the vector's contents, as a reference that runs the old body without
  the set. This is the proof that moving the code changed nothing.
- **Hit**: the same camera twice: `recomputes` is 1, the second
  `Selection` shares the vector (`Arc::ptr_eq`), nothing is rebuilt.
- **Miss**: a yaw change of one degree, a zoom change of 0.001, a
  `camera_target` of the scene centre against `None` (same camera,
  different flag): each recomputes.
- **Key completeness, as an enumeration**: the test lists every field of
  `SelectionInputs` and pins each one as session-fixed by asserting
  that a second `select` with the same camera and flag, after the
  inputs were rebuilt from the same scene, is a hit. For the two
  per-frame fields that are not inputs it pins the argument: a
  `camera_target` of the scene centre against `None` yields the same
  camera and recomputes through the flag (the Miss case above), and a
  `camera_target` elsewhere yields a different camera and recomputes
  through the key. There is no other per-frame input: `draw_frame`
  already refuses size, supersample, and lighting changes.
- **Set matches vector**: `desired_set` has exactly the elements of
  `desired`, once each, for every camera tested.

Unit test in `camera.rs`: equal options give equal cameras; one degree
of yaw or 0.001 of zoom gives unequal ones.

GPU integration tests in `crates/render/tests/gpu.rs`, named
`gpu_page_residency_selection_*`, skipping on `BACKEND_UNAVAILABLE`:

- `gpu_page_residency_selection_recomputes_once_on_a_still_camera`:
  `scattered_pages_scene(100)` with `pages_per_frame` 100, so the
  first frame converges; `selection_recomputes` is 1 after that frame
  and after ten more. The counter is the assertion; no wall-clock
  comparison.
- `gpu_page_residency_selection_recomputes_on_each_moving_frame`:
  the same session, zoom changed on three consecutive frames and then
  held: the counter rises by exactly three and then stops.
- `gpu_page_residency_selection_parity_after_a_move_and_a_still_run`:
  converge at camera A, move to B and converge, hold B for two more
  frames, and before comparing the image with the flat session at B
  assert two things: `missing_pages == 0`, because a budget that cannot
  hold B's pages makes a different image legitimately; and
  `selection_recomputes` equals its value on the previous frame, which
  is what proves the compared frame was served from the cache and not
  recomputed. Without that assertion the test could compare a
  recomputed frame, which is the old path and proves nothing about the
  cache.

Measurement gate: the Forbidden City row, before and after, with the
command above.

## Boundaries

- Always: byte parity at every tested camera; the first frame does the
  same work as before; a camera move never serves a stale selection;
  the numbers go in the doc with the command that produced both rows.
- Ask first: an epsilon on the camera comparison; changing the
  `select_us` window after the measurement.
- Never: change the image at a given camera; key on anything but the
  camera and the auto-fit flag; let the cache outlive the session.

## Success Criteria

- On the Forbidden City world at zoom 1, a still camera's per-frame
  `residencySelectUs` is under 1 ms after the first frame, from
  2,800 ms. **Measured with the spec's command on both commits: frames
  2 to 6 went from 2,870 / 3,026 / 2,901 / 2,849 / 2,864 ms to 0.01 /
  0.01 / 0.02 / 0.02 / 0.03 ms.** Six-frame `loadMs` 17,535 to 2,976.
- `selectionRecomputes` is 1 after N still frames since open, and
  N after N moving frames since open. **Met:** the still-camera GPU
  test holds 1 over ten frames; the moving test rises by exactly three
  over three zoom changes and then holds.
- Every existing GPU test passes with unchanged assertions, and the
  three `gpu_page_residency_selection_*` tests pass with an adapter.
  **Met:** 52 GPU tests.
- The bench's `loadMs` on `000003` and `四边形大宗` does not regress.
  **Met:** `000003` 836 to 688 ms; `000001` 1,644 to 1,843 ms, within
  run-to-run noise for that scene. Both with `selectionRecomputes` 1.

## What the Review Changed

- Required A: `missing_pages` under one invariant on every frame. The
  first draft subtracted `loaded_this_frame` only on cached frames, so a
  converging first frame would have reported every page missing.
- Required B: `camera_target` left `SelectionInputs`. It reaches the
  selection through `camera.center` and the flag; the first draft's
  "every input is session-fixed" was false with it in the list, and its
  key test could not fail.
- Consider C: `from_iter` on a distance-ordered vector is a full sort.
- Consider D: the parity test asserts the compared frame was a hit.
- Consider E: a hit costs the stale scan; the measured 0.01 ms is lower
  than the 0.2 ms estimate because six frames hold 192 pages, not
  3,840.
- Found while implementing: `pages` is keyed by origin, so the
  membership set holds origins, not page indices as the first draft
  said.

## Open Questions

- The load loop's `desired` scan is outside the `select_us` window and
  estimated at 5 to 12 ms on the Forbidden City world (244,721 lookups
  into a map of 192 to 3,840 entries). If the bench shows any part of a
  converged still frame above 1 ms with mesh and upload at zero, the
  scan is that part and gets its own small slice: skip it when the
  selection was a hit and the resident set did not change.
- `Selection` clones three `Arc`s on a hit. Whether to return a borrow
  instead depends on `prepare_pages` holding it across `&mut self`
  calls to `evict_page`; the clone is the simple answer and costs
  three refcount bumps. Left as is unless the measurement says
  otherwise.
