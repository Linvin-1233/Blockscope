# Plan: Residency Selection Cache

Spec: `tasks/residency-selection-cache-spec.md`

## Overview

`PageResidencySession::desired_pages` recomputes the wanted pages every
frame: a viewport test over every drawable page, the occlusion search,
and a distance sort. On the Forbidden City world that is 2.8 s per
frame, identical frame to frame on a still camera. `prepare_pages` then
rebuilds a 244,721-key membership set and does 244,721 map lookups to
count the missing. This slice moves the selection into a pure-CPU
`residency_select.rs` with a one-entry cache keyed on the derived
`Camera` and the auto-fit flag, caches the membership set and the cull
with it, and maintains `missing_pages` incrementally.

## Architecture Decisions

- **`SelectionInputs` borrows only session-fixed data.** `page_graph`,
  `drawable`, `all_pages`, `bounds`, `width`, `height`. The target the
  pages are ranked by is `camera.center`, which is the explicit target
  when one is given and the scene centre otherwise, so `camera_target`
  is not an input. That is what makes `(Camera, bool)` a complete key.
- **`Selection` is three `Arc`s.** `desired: Arc<Vec<[i32; 3]>>` in
  distance order, `desired_set: Arc<BTreeSet<[i32; 3]>>` built from it,
  `cull: Arc<PageCull>`. A hit clones the three handles. The set is
  built with `BTreeSet::from_iter` on a miss: a sort in page-index
  order (the vector is in distance order, so the sort is real) plus a
  bulk build, cheaper than n inserts.
- **`SelectionCache::select` is the only entry.** `&mut self`, takes
  `&Camera`, the flag, and `SelectionInputs`. A hit returns the stored
  selection; a miss runs `Selection::compute` (the former body of
  `desired_pages`, verbatim apart from building the set), stores it
  with the camera and flag, and increments `recomputes`.
- **`Camera` derives `PartialEq`.** All fields are plain floats or
  float arrays; `scene_span` is gpu-only and `f64; 3]`. Nothing in the
  repository compares cameras today. Exact comparison: a false hit
  draws wrong pages, a false miss only costs the recompute the old path
  paid.
- **`missing_pages` under one invariant.** `desired.len() -
  resident_desired - loaded_this_frame`. `resident_desired` is counted
  in the stale scan (before the load loop), `loaded_this_frame` is the
  loop's existing counter. Eviction never enters because a page is
  evicted only when not desired. This replaces the 244,721-lookup count
  after the loop and is exact on the first frame of a converging scene.
- **`page_cull: Option<Arc<PageCull>>` stays as a field** beside the
  cache. `draw_frame` reads the three page counters from it while
  `selection` is not borrowed; routing the reads through the cache
  would couple the frame's statistics to the cache's interior. One
  refcount bump per frame.
- **`select_us` covers the selection side of the frame**: the consult
  or recompute, the stale scan, eviction. It excludes mesh, upload, and
  the uniform rebuild, which `mesh_us` and `upload_us` cover. The load
  loop's scan over `desired` is after the window and is a follow-up.

## Components

| Component | File | Change |
| --- | --- | --- |
| `Selection`, `SelectionCache`, `SelectionInputs`, `compute` | `crates/render/src/rasterizer/gpu/residency_select.rs` (new) | the moved `desired_pages`; unit tests without a device |
| module | `crates/render/src/rasterizer/gpu/mod.rs` | `mod residency_select;` |
| `Camera` | `crates/render/src/camera.rs` | `derive(PartialEq)`; equality test |
| session | `residency.rs` | `selection` field; `page_cull: Option<Arc<PageCull>>`; `prepare_pages` uses the selection and the invariant; `desired_pages` removed |
| statistics | `crates/render/src/rasterizer.rs` | `selection_recomputes` (serde default) |
| tests | `crates/render/tests/gpu.rs` | `gpu_page_residency_selection_*`: counters and parity |
| bench | `crates/cli/examples/page_residency_bench.rs` | `residencySelectUs`, `selectionRecomputes` in the JSON and the trace |
| docs | `docs/performance-interactive.md`, `tasks/todo.md` | "Selection cache" row, before and after |

## Order

1. `residency_select.rs` with `Selection::compute` as a verbatim move
   and the equivalence unit test against a reference that is the old
   body. Gate: `cargo test -p blockscope-render --features gpu --lib
   residency_select`; `residency.rs` still calls its own
   `desired_pages`, nothing else changed.
2. `SelectionCache` with hit/miss, the set, and the enumeration test;
   `Camera` derives `PartialEq` with its test. Gate: the same command
   plus `--lib camera`.
3. Session wiring: `selection` field, `Arc<PageCull>`, the invariant,
   `select_us` window, `selection_recomputes`, `desired_pages`
   deleted. Gate: every GPU test passes byte-identically with unchanged
   assertions, which is the proof the invariant reports 0 on a
   converging first frame; `residency.rs` is under 800 lines or the
   remainder is a named follow-up.
4. The three `gpu_page_residency_selection_*` tests. Gate: all pass
   with an adapter; 52 GPU tests.
5. Bench fields, the before row on the commit before step 1 with the
   spec's command, the after row, docs.

Steps are sequential. Step 1 is a move with a test that pins it. Step 3
is the one that changes behaviour; steps 4 and 5 only observe it.

## Risks

- **`desired_pages` reads `options.camera_target` today.** The move
  replaces that with `camera.center`. They are equal by construction of
  `Camera::new` (line 87), and the equivalence test in step 1 compares
  against the old body on an auto-fit camera and a targeted one, so a
  discrepancy fails there, not in the session.
- **The stale scan counts `resident_desired` before the loop, and a
  page evicted in that scan is removed from `pages`.** So the count is
  of pages that stay. A page that stays and is desired is counted once;
  a page that stays and is not desired is evicted and not counted. The
  invariant holds from the first frame because `resident_desired` is 0
  then and `loaded_this_frame` is however many loaded.
- **`Camera::PartialEq` on floats.** `center`, `scale` and the rest are
  produced by the same arithmetic from the same options, so two cameras
  from equal options are bit-equal; a camera from changed options
  differs in `forward`, `center`, or `scale`. NaN cannot occur: the
  constructor rejects a degenerate forward and a non-finite scale.
- **`residency.rs` length.** It is 1,151 lines; the move takes out about
  60 and adds about 20. It will still exceed 800. The remainder is a
  named follow-up (`CachedPage` and the arenas into their own module),
  not part of this slice.
- **The load loop's `desired` scan** (244,721 `contains_key` lookups on
  the Forbidden City world, estimated 5 to 12 ms) is unchanged and
  outside `select_us`. The bench's converged still frame is the
  measurement; if it is above 1 ms with mesh and upload at zero, the
  scan is the follow-up.
- **Stale binary after `.wgsl` edits.** Not applicable: no shader edits.

## Verification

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

The Forbidden City row is taken with that command on the commit before
step 1 and on the final commit; the trace's `selectMs` per load frame
is the before/after pair, and the JSON's `residencySelectUs` on the last
frame is the summary number.
