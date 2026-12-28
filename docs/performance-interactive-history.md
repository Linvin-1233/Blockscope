---
title: "Page residency and streaming"
description: "How earlier builds handled scenes larger than the GPU cache."
---

This archive records dated experimental versions, not current implementation
status or guarantees. References to defaults, subsequent work, and unresolved
issues apply to the corresponding experiment. Unless noted, runs used the
reference host and timing method from [Interactive geometry and culling](/performance-geometry-history);
the CPU model identifies that measurement source, not the reader's hardware.
Current measurement guidance is in [Measuring frames](/performance-interactive).

## Residency, 2026-11-29

`PageResidencySession` keeps only the 16^3 pages the camera wants instead
of the whole mesh, so a scene larger than the working set can still be
drawn. Spec: `tasks/interactive-framerate-layers-spec.md`, "Layer 3".

```bash
cargo run --release -p blockscope-cli --features gpu --example page_residency_bench -- \
  fixtures/private/<scene>.litematic fixtures/private/texture/26.2-Fabric.jar 1280 720 4 512 200
```

Arguments are `<file> <jar> <width> <height> <zoom> <budget_mb> <max_frames>`.
The bench loads pages at 32 per frame until every page in the frustum is
resident or the budget is full, then times 60 steady-state frames. A
steady-state frame is `render_frame_no_readback` followed by
`wait_for_gpu`, so the number is the real frame time, not just the CPU
encode.

### Before and after

Before this layer the session encoded 92-byte records into one buffer per
page and rebound the vertex buffer for every page.

| `000001` textured, 720p, 4x, 512 MB | Before | After |
| --- | ---: | ---: |
| Load, pages resident | 129 pages in 74.7 s, never converged | 152 pages in 2.3 s |
| Steady-state frame p50 | 1.87 s/frame CPU, no GPU wait | **25.3 ms** (p95 27.9 ms) |
| `set_vertex_buffer` per frame | 1 per page (129) | **2** (arena + fallback) |
| Visible quads per frame | 2,913,774 | 3,531,719 |

| `000002` textured, 720p, 4x, 512 MB | Before | After |
| --- | ---: | ---: |
| Steady-state frame p50 | not measured | **6.3 ms** (p95 7.0 ms) |
| Pages resident | n/a | 443 |
| `set_vertex_buffer` per frame | n/a | 2 |

Color-only `000001` (same camera and budget, measured through a scratch
harness that differs from the bench only in using `ColorBlockCatalog`):
436 pages resident, 7.84M visible quads, CPU 9.4 ms, GPU 19.8 ms p50,
2 binds. The spec's 50 ms gate is met on both.

### Allocation and admission findings

- The measured page density determined the slot cap. `SLOT_QUADS` started at
  3 * 16^3 = 12,288, the most quads a page of full cubes can expose. On
  `000001` the per-page drawable count was p50 34,437, max 35,568 (a
  material catalog has stairs, fences, and plants that emit many quads per
  block), so every page overflowed and none used the arena. The revised cap was
  9 * 16^3 = 36,864, 1,179,648 B per slot.
- Admission changed from per-page to per-quad qualification. The first version sent a page
  to a private fallback buffer if any quad failed to qualify. Nearly every
  catalog page contained an off-grid quad, producing zero compact draws and
  172 binds per frame. The revised path put eligible quads in the arena slot
  and remaining quads in one shared fallback buffer, matching the offline
  region split. Each frame recorded two binds.
- The loader stopped when the next ranked page could not fit. Checking the budget after
  encoding made the loader mesh and encode every still-missing page every
  frame and discard it: 1,350 page builds per frame, 12 s of CPU, for a
  steady image. The revised loop stopped at the first ranked page that did
  not fit.
- Fixed-size slots wasted budget on sparse pages. Each resident page is
  charged one slot regardless of fill. With 512 MB and 1.125 MB slots the
  arena holds 455 pages; the 4x camera on `000001` wants 1,524, so
  1,372 were reported missing in the textured 152-page run. The theoretical
  455-slot count did not include that run's fallback cost. The specification
  left fixed worst-case slots versus variable allocations unresolved.
  These measurements motivated variable sizing: color-only
  `000001` keeps 240k fallback records against 7.84M compact quads, so
  the compact records are what the budget should track.
- The textured catalog required substantial fallback storage. With the 26.2 jar, 3.88M of
  `000001`'s resident records are full 92-byte fallback records (357 MB of
  the 536 MB budget). The earlier 73% figure referred approximately to the
  arena-only quad share, not the state share; 15,283 of 23,815 textured
  states were arena-only in the layout study. That is why textured holds 152 pages where color-only holds 436.
  The compact record cannot help those quads; the residency budget does.

### Budget scaling after the three-layer integration, 2026-11-29

Measured after all three layers were merged, on an otherwise idle machine,
`000001` textured, 720p, 4x zoom:

| Budget | Pages resident | Visible quads | Frame p50 | p95 | Binds |
| --- | ---: | ---: | ---: | ---: | ---: |
| 512 MB | 152 of 1,524 | 3.53M | 25.3 ms | 29.5 ms | 2 |
| 1024 MB | 304 of 1,524 | 7.06M | 56.8 ms | 62.3 ms | 2 |
| 2048 MB | out of memory | n/a | n/a | n/a | n/a |

Doubling the budget doubled both resident pages and visible quads; frame p50
increased by about 2.2x. The original summary's “1.5x the pages” does not match
the 152-to-304 table rows. The result was consistent with geometry-dependent
cost after removing per-page binding overhead; it did not isolate every cost. The 4 GB card's 2.35 GB working set cannot hold the
whole 4x frustum of textured `000001` at fixed 1.125 MB slots; 1024 MB is
the largest budget that fits, and it draws 20% of the wanted pages.

In this version, the fallback buffer was allocated with `create_buffer` plus
`write_buffer` rather than `mapped_at_creation`: wgpu stages a mapped
buffer through a size-capped copy that fails well below `max_buffer_size`
on a 357 MB fallback. The loader also bounds the fallback's combined bytes
by the device's single-buffer limit and refuses a page rather than failing
at upload.

### Occlusion-guided page requests, 2026-11-29

Spec: `tasks/residency-occlusion-requests-spec.md`. The tested residency session
built the layer 2 `PageGraph` at open and ran the frame session's occlusion
search before ranking pages. A page the search
rejects is never meshed, uploaded, or charged against the budget. The
statistics carry `pagesTotal`, `pagesFrustum`, `pagesOccluded`, and
`pagesDrawn`; `missingPages` keeps its wanted-but-not-resident meaning so
the bench's stall detection still converges. The image is byte-identical
to the flat session on `sealed_cavity_scene` at 4x zoom, where the 27
interior pages are no longer requested.

A useful indicator was the number of pages whose six faces were all closed by
opaque full cubes. The bench reports it as
`wallPages`. A face is closed only when all 256 blocks along it are
opaque full cubes, so any glass, stair, fence, plant, or fluid on a
16x16 face opens it.

| Scene, 720p, 4x, 512 MB | Occupied | Walls | Frustum | Occluded | Desired | Resident |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `000003` textured | 16,384 | 16,384 | 10,026 | 8,074 | 1,952 | 455 |
| `000001` textured | 2,744 | **0** | 1,524 | **0** | 1,524 | 152 |

`000003` is a column of 17 opaque materials: every page is a wall, the
search hides 80% of the frustum, and the wanted set drops from 10,026 to
1,952. `000001` is a material catalog of 23,815 states; non-cube states
are scattered through every 16x16 face, so no face closes, no page is a
wall, and the search reaches every page. This is the same effect the
culling section recorded for `000002`, at its extreme. This six-face page-level
predicate found no occluders in `000001`. The result limits that predicate on
this fixture; it does not rule out other visibility algorithms.

Frame time on `000001` is unchanged within noise (p50 25.1 ms before,
26.3-27.0 ms after; the session does the same work). The graph build is
one pass over the blocks and is inside `loadMs` (2.39 s before, 2.14-2.17
s after, both dominated by meshing the first 152 pages).

### Implementation conclusions at the time

- The residency path and frame session shared one cull
  (`cull::page_cull`); the root selection moved out of `frame.rs` so the
  two cannot drift.
- The viewport predicate must be geometric and keyed by page index. The
  first wiring passed mesh page origins (block coordinates) to a graph
  keyed by page index, so every page was unknown and nothing was
  occluded; the second passed page index to a predicate that expected
  block origin, so the frustum was wrong. Both are pinned by the GPU
  tests on `sealed_cavity_scene`.
- `wallPages` described available six-face occluders. Stone or plank walls
  could close faces; non-cube or glass-heavy geometry could keep them open.
  No performance result for an unmeasured build followed from that field alone.
- The report proposed variable slot sizing for `000001` (a theoretical 455 of
  1,524 wanted pages at fixed 1.125 MB slots, before fallback costs) and a
  wider compact record. The earlier 73% fallback summary described quads,
  not textured states.

### Arena growth and the working-set cap, 2026-12-02

Spec: `tasks/residency-arena-growth-spec.md`. Before this the residency
session reserved the whole byte budget as one arena buffer in `new`, so
a 1536 MB or 2048 MB budget failed with `Out of Memory` before the first
frame while a 1024 MB budget used 342 MB of its 1024 MB arena. Two things
changed. The arena opens at one 64-slot increment (about 72 MB) and grows
by a GPU-side copy when a page needs a slot. And the page budget is
clamped to the card: `min(request, working set - fixed - headroom)`,
where `fixed` is targets, readback, and the atlas, and the headroom is 40
percent of the working set.

| Budget | Before | After | Arena | Resident | Load | Frame p50 |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| 512 MB | 152 pages | 152 pages | 216 MB | 511 MB | 2.3 s | 30 ms |
| 1024 MB | 304 pages, 1024 MB arena | 304 pages, 360 MB arena | 360 MB | 1023 MB | 9.1 s to 6.4 s | 63 ms to 42 ms |
| 2048 MB | Out of Memory | 416 pages | 504 MB | 1,468 MB | 8.1 s | 83 ms |

`000001` textured, 720p, 4x zoom, 4 GB reference card.

#### Basis for the 40 percent headroom

The steady-state boundary was measured first: 1024 MB of pages plus a
256 MB atlas runs, 1536 MB fails, against a 2.36 GB working set, so the
usable range is 55 to 75 percent. A 25 percent headroom put the cap at
1,768 MB and the 2048 MB budget still failed, at 1,723 MB resident. The
trace (`BLOCKSCOPE_RESIDENCY_TRACE=1`) showed why: the failure is not at
steady state but at the load-time peak. `rebuild_fallback` creates the
new fallback buffer before the old one is dropped, so for one submit the
fallback exists twice. On `000001` the fallback is two thirds of the
resident bytes, so that duplicate is about 1.1 GB. Forty percent keeps
the steady state near 60 percent of the working set and leaves room for
the duplicate. The arena growth copy adds only one increment (72 MB) of
peak, because the new buffer is one increment larger than the old.

The report proposed incremental fallback uploads as a way to evaluate a
reduction toward 25 percent headroom. It did not establish that this would be
sufficient. The constant came from one host; measurements on other cards
were not available in this experiment.

#### Experimental conclusions

- The arena is no longer a pre-allocation. The 1024 MB budget went from a
  1024 MB arena to 360 MB, and its frame time from 63 ms to 42 ms with
  the same 304 pages resident; the gain is consistent with less memory
  pressure on the card, not with any draw-path change.
- A 2048 MB budget opens on the 4 GB card and loads 416 pages, 2.7x the
  512 MB budget, because the cap is 1,403 MB rather than a refusal.
- `effectiveBudgetBytes` in the bench output is the number to compare
  against `requestedBudgetBytes`; when they differ the card, not the
  caller, set the budget.
- `rebuild_fallback` was the largest identified avoidable load-path cost:
  it is the load-time peak above, and it is also why `loadMs` grows
  faster than the page count (304 pages take 6.4 s, 416 take 8.1 s,
  while 152 took 2.3 s). The report proposed incremental fallback uploads.

### Byte arenas, 2026-12-02

Spec: `tasks/residency-byte-arena-spec.md`. The fixed 1.125 MB slot and
the rebuilt fallback buffer are both gone. A page's compact records take
one size-class allocation (8 KB to 2 MiB, powers of two) in the compact
arena; its fallback records take one contiguous first-fit range in the
fallback arena. Both are written once at load. Nothing is rebuilt when the
resident set changes. Region uniform slots are independent of arena
offsets.

| Scene, 720p, 4x | Budget | Before | After | Charged | Load | Frame p50 |
| --- | ---: | --- | --- | ---: | ---: | ---: |
| `000003` textured | 512 MB | 455 of 1,952 pages, 536 MB | **1,952 of 1,952**, 16 MB | 16 MB | 0.8 s | 5.1 ms |
| `000001` textured | 512 MB | 152 pages, 511 MB | 135 pages, 437 MB | 437 MB | 1.8 s | 25 ms |
| `000001` textured | 1024 MB | 304 pages, 6.4 s | 300 pages, 4.0 s | 972 MB | 4.0 s | 39 ms |
| `000001` textured | 2048 MB | 416 pages, 8.1 s | 406 pages, 6.3 s | 1,316 MB | 6.3 s | 59 ms |

"Before" is the arena-growth slice above, with fixed slots.

#### Allocator selection

The spec first had both arenas on size classes. On `000001` that halved
the resident pages: its fallback pages are 2.4 MB, which lands between the
2 and 4 MiB classes and wastes 40 percent, and the contiguous buffer it
replaced had no waste at all. Fallback record counts do not cluster, so
size classes wasted capacity in this workload. Byte-range first-fit avoided
that class rounding. Equal page sizes alone did not guarantee fragmentation-free
growth, as the 512 MB result below demonstrated. Compact records do cluster (`000003` at 256 quads, `000001`
at about 21,000), so classes fit them, and `000003` is the proof: 1,952
pages at 8 KB each in 16 MB.

#### Measurement interpretation

- Small-page geometry benefited most in this comparison. `000003` holds every wanted page
  in 512 MB at 16 MB charged. Under fixed slots it held 23 percent of them
  at 536 MB.
- `000001` did not gain resident pages and lost some at 512 MB. Its compact
  class rounds 0.7 MB up to 1 MiB (30 percent waste) and its fallback
  first-fit leaves holes: at 512 MB the largest free fallback range is
  1.7 MB against a 2.4 MB page, so the arena grows 21 times and still
  holds fewer pages than the fixed slot did. At 1024 and 2048 MB it is
  within noise of the fixed-slot row on pages and ahead on load time
  (6.4 s to 4.0 s), because `rebuild_fallback` is gone.
- The measured headroom remained 40 percent, for a different reason. It was
  raised for the fallback duplicate; with that duplicate removed, 32 and
  25 percent both still fail on `000001` at 2048 MB. What the headroom
  covers is the gap between arena capacity and charged bytes: compact
  class rounding, fallback first-fit holes, and whole growth increments.
  At a 1,316 MB charge the arenas hold about 1.4 GB and the atlas another
  256 MB. A lower constant remained contingent on further capacity and peak measurements.
- The initial allocation layout affected growth frequency. The first design
  allocated one range of every class on open. Any scene past a single
  page then grew once per page, and a budget smaller than the opening
  arenas could not grow at all. Every class now gets an equal share of the
  first increment (868 of 8 KB, 3 of 2 MiB), and a scene of any one page
  size holds dozens of pages before the first growth.

#### Limitations recorded at this stage

- `000001`'s compact class waste: 0.7 MB rounds to 1 MiB. A 768 KB class
  would halve it; the class table is powers of two for alignment, so this
  needs either a non-power-of-two class or a finer grid below 1 MiB.
- `000001`'s fallback holes: first-fit grows 21 times at 512 MB because
  evicted 2.4 MB ranges do not always rejoin into something a 2.4 MB page
  fits. A larger fallback increment, or coalescing on growth, would
  reduce the growths; the page count would not change much because the
  holes are already counted against the budget.
- `slot_bytes()` and `slot_quads()` remain on `PageResidencySession` as
  aliases for `MAX_CLASS_BYTES`; callers used them to mean the largest class.
  Their removal was proposed, not recorded as complete at this stage.

### Host cache, 2026-12-02

Spec: `tasks/residency-host-cache-spec.md`. A page evicted from the
arenas keeps its encoded records in a bounded LRU cache in host memory;
when the camera comes back the page is uploaded from the cache instead of
meshed. The budget is ten percent of host RAM, clamped to 64 MiB..8 GiB;
the render crate does not probe RAM, the caller passes the budget through
`with_host_cache_bytes`. The cache used page origin as its key because record generation depended on
the lighting profile and frame origin, both fixed at `new`.
In that version, `draw_frame` rejected lighting changes.

| Scene, 720p, 4x | Cache | First load | Revisit | Revisit hits / misses |
| --- | --- | ---: | ---: | ---: |
| `000003` textured, 512 MB | on, 4.9 GB budget | 806 ms | **289 ms** | 1,919 / 0 |
| `000003` textured, 512 MB | off | 784 ms | 776 ms | 0 / 1,919 |
| `000001` textured, 1024 MB | on | 3,904 ms | 155 ms | 94 / 136 |

Revisit is measured by the bench: it zooms 8x further so pages leave,
then returns to the original camera and loads until nothing is missing.
The frame's `loadMs` and `revisitMs` are wall time including the GPU wait.

#### Revisit results

- `000003` completed the selected view on revisit. Of the 1,952 desired
  pages, the measured revisit reported 1,919 cache hits and no misses.
  Revisit time was 0.36x the first load, consistent with avoided meshing. With the cache off the
  revisit matched the first load within noise, supporting cache reuse as the
  source of the measured improvement.
- `000001` revisited faster but still required meshing. The 32x zoom loads new
  pages, which evict the original ones before all of them are cached;
  on the return 94 come from the cache and 136 are meshed. The budget
  was not the limit (the cache budget was 4.9 GB); residency behavior was.
  This camera jump required remeshing some previously visited pages.
- Host-cache record usage was reported separately. `hostCacheBytes` in the bench
  is the cache's charge; resident pages hold their own `Arc` on top, so
  this record accounting included resident records plus cached records, not
  total process memory. On
  `000003` that is 16 MB plus 16 MB.
- The session fixed lighting at construction. Records carry AO bytes from the profile in
  effect at load; a frame under another profile is refused rather than
  served the wrong bytes. No caller in that version changed lighting mid-session.

### `000001` image coverage, 2026-12-03

Rendered through the residency session at 720p, 4x zoom, with textures.

| Budget | Resident / wanted | Load | Frame p50 | Edge |
| --- | ---: | ---: | ---: | --- |
| 512 MB | 135 / 1,524 (9%) | 1.8 s | 25 ms | pages missing at the corners |
| 1024 MB | 300 / 1,524 (20%) | 4.3 s | 39 ms | fewer gaps |
| 2048 MB (cap 1,403) | 406 / 1,524 (27%) | 6.7 s | 59 ms | none visible at this camera |

The initial visual inspection reported no missing textures, incorrect colors,
or flicker in the drawn area. That observation was not a pixel-parity result:
the 2026-12-04 shader investigation below found rotated UVs and incorrect
cutout depth on the interactive compact path. The scene contained a dense
random mix of 23,815 block states. At 512 MB, `desired_pages` ranked pages by
distance to the camera target, leaving gaps at the corners when the budget was
exhausted. The measured 40 fps did not imply continuous loading; pages appeared
in batches of 32 during camera movement.

`000003` for contrast, same card, zoom 1: 4,232 of 4,232 pages resident,
15 ms per frame, 0.8 s load, with no missing pages in that selection.

#### Resolution reduction and geometry cost

The report considered low-resolution rendering followed by FSR-style
upscaling. This did not reduce the dominant vertex-processing cost on `000001`.

| Zoom | Quads per screen pixel |
| --- | ---: |
| 4x | 6.6 |
| 1x (auto-fit) | 38 |
| whole scene, 130M quads on ~260k cube pixels | 500 |

Each page holds about 49,000 quads (23,000 compact, 26,000 fallback) and
projects to about 7,400 pixels at 4x. The vertex shader transforms all
of them every frame. Fragment work also depends on overdraw and coverage;
it is not necessarily one invocation per output pixel. Lower resolution
reduces pixel coverage but leaves vertex processing unchanged. Halving both
dimensions quarters the output pixel count, not halves it. The report
identified fragment-dominated cases such as `000003` at 4K as more suitable
upscaling candidates; this did not establish an FSR speedup.

#### Page-impostor feasibility

The report used quads covering about 0.08 pixels to motivate an impostor
experiment. A visual comparison downsampled the 4x render to 8 pixels per
page and enlarged it with nearest-neighbour sampling; the random material
mix appeared similar, but no pixel-equivalence result was recorded.
The same representation could erase doors and window frames in a structured
build. The proposal therefore required distance-dependent selection rather
than global replacement.

The proposed page impostor would bake geometry into a small texture per view
direction and draw one quad instead of 49,000. Under the orthographic camera an impostor depends only on the
view direction, not on position, which is a large simplification over
the perspective case. The cost is the number of direction slices: at 4
pixels per block a 5 degree turn moves a block 8 deep by about 2.8
pixels, so slices every few degrees, or a relaxation that accepts
blur between them. Feasibility spec: `tasks/page-impostor-feasibility.md`.

### Redstone structure `四边形大宗`, 2026-12-03

A 53 x 40 x 31 redstone machine (v7, data 3953, 12,322 block entities,
37 percent air). It was the first built structure in this experiment's private fixture set,
rather than a solid stress cube.

| Camera | Resident / wanted | Frustum | Occluded | Load | Frame p50 |
| --- | ---: | ---: | ---: | ---: | ---: |
| zoom 1 | 24 / 24 | 24 | 0 | 65 ms | 1 ms |
| zoom 4 | 23 / 23 | 23 | 0 | 67 ms | 1 ms |
| zoom 16 | 18 / 18 | 18 | 0 | n/a | 1 ms |

Eighteen MB charged, every page resident, one millisecond a frame. These
historical numbers covered the opaque/cutout layers only: residency still
dropped translucent geometry at that date. Full page residency alone did
not establish image completeness. The translucent layer was connected on
2026-12-05, as recorded below.

The page-level search found no occluders. `wallPages` is 0 of
24. The machine is an open frame of redstone dust, glass, repeaters,
and stairs; a face closes only when all 256 blocks along it are opaque
full cubes, and no face of this build is. A finer graph does not change
that: an opt-in diagnostic (`cull::tests::finer_cells_close_faces_on_a_real_build`,
`BLOCKSCOPE_CULL_SCENE=<file>`) counts closed cells at 16, 8, 4, and 2
blocks: 0 percent, 0, 0, and 7. The scene has almost no opaque surface
to hide anything behind, so there is nothing for any page-level search
to find. This result did not support a finer graph for this fixture; it did not rule
out benefits on other builds with opaque walls.

The report excluded this fixture from the impostor experiment: its measured
one-millisecond frame time offered little optimization scope, and repeated
horizontal layers were a weak test of structural loss. A hollow build with
doors and windows remained unmeasured at this stage.

### Residency transparency and incomplete previews, 2026-12-05

Before the 2026-12-05 change, the residency encoder skipped translucent quads.
The revised encoder
encoded compact and fallback translucent records separately, uploaded them
under the opaque-record budget, drew against opaque depth using the existing
WBOIT pipelines, and composited once. Opaque-only scenes do
not allocate translucent arenas or composite. Admission covers both layers
atomically; eviction and the host cache retain both layers. An adapter
without WBOIT refuses a translucent page explicitly.

The local `blockscope-view` window had a second defect: it loaded at most
32 pages per frame but requested no next redraw after presenting. A still
window could remain partly loaded until another input event. The revised window
requested another frame while loading progressed, stopped when ready or
resource-limited, and labeled the title `loading`, `ready`, or `budget limited`.
Its `--png` waits for loading to settle; `--frames N` caps a smoke run and
exits when loading settles, using the same redraw scheduling as normal use.

Historical commands from the local window directory, using the 26.2 client jar.
The absolute paths refer to that test environment:

```powershell
cargo run --release -- D:/vscodeProj/Blockscope/fixtures/private/四边形大宗.litematic D:/vscodeProj/Blockscope/fixtures/private/texture/26.2-Fabric.jar --frames 40 --png C:/Users/weizh/AppData/Local/Temp/opencode/residency-fixed.png
cargo run --release -- D:/vscodeProj/Blockscope/fixtures/private/000002.litematic D:/vscodeProj/Blockscope/fixtures/private/texture/26.2-Fabric.jar --frames 500 --png C:/Users/weizh/AppData/Local/Temp/opencode/residency-000002-fixed.png
```

Both runs use 1280x720, supersample 1, sphere fit, default yaw/elevation,
and the default 512 MiB page budget. An initial small-scene run rendered
40 identical complete frames; the final rebuilt window exits after its
first complete frame with the smoke flag.

| Scene | Resident / desired | Missing | Translucent triangles | Result |
| --- | ---: | ---: | ---: | --- |
| 四边形大宗 | 24 / 24 | 0 | 26,032 | Glass walls and panels restored |
| 000002 | 2,756 / 13,824 | 11,068 | 8,470 | Settles at frame 88; budget limited |
| 000002, `--budget 1024` | 6,200 / 13,824 | 7,624 | 18,726 | Settles at frame 195; budget limited |

The large sample still cannot show a complete scene under this budget.
Its partial height is missing resident pages, not evidence that decoding
discarded vertical coordinates. Raising `--budget` is bounded by the GPU
working-set cap and arena capacity limits; `missing == 0` is the completeness check. The redraw fix
does not make an oversized scene fit in memory.

Four synthetic yaws preserve CPU coverage for glass, ice, and off-grid
fluid surfaces; regressions also cover both-layer admission, eviction,
host-cache revisits, per-layer triangle totals, and compact overflow.
The existing opaque residency parity assertions remain unchanged. These
checks do not establish exact sorted-alpha color parity for overlapping
translucent surfaces; the residency path uses WBOIT.

A CPU reference was also generated with the CLI (`render`, `--client-jar`,
`--backend cpu --sphere-fit --width 1280 --height 720 --supersample 1`).
On `四边形大宗`, alpha coverage comparison found 0 CPU-only pixels and
2 GPU-only pixels at (849, 173) and (851, 174); 41,455 of 921,600 pixels
had any RGBA difference. The real scene therefore restores all CPU-visible
coverage but does not meet the spec's strict zero-extra-pixel criterion.
The two extra opaque edge pixels and the unmeasured parts of the performance
matrix remained unresolved in that experiment. Exact CPU image parity was
not established.

Validation recorded for the 2026-12-05 build: workspace library/binary/integration tests with the GPU feature,
all 53 existing GPU tests, four new residency GPU regressions, CPU goldens,
and four local-window unit tests passed. Strict workspace all-target clippy
passed with `blockscope-cli/gpu,blockscope-cli/diagnostics`. The unmodified
`cargo xtask check` stopped because `examples/cost_attribution.rs` referenced
diagnostic-only render exports without requiring the diagnostic feature.
This was a recorded limitation of that validation run. The workspace suite with
`blockscope-cli/gpu,blockscope-cli/diagnostics` also passed: 1,180 tests,
0 failures, 13 existing ignored tests, including the expensive private
`000001` attribution baseline with its original assertions.

### The Forbidden City world: 477 million blocks, 2026-12-03

`test-No2/故宫.litematic` (40 MB, 122 regions, 5120 x 256 x 6656,
476,584,022 non-air blocks, 12,090 block entities, 1 diagnostic). This
terrain-containing world had fifty times `000001`'s block count and 265 times
its 16^3 page count (729,088 versus 2,744). It was the largest residency input
recorded at that stage.

The closed-cell diagnostic, run in release because the block loop is
785 seconds at this size:

| Cell | Occupied | Closed on every face | Percent |
| --- | ---: | ---: | ---: |
| 16 | 729,088 | 20,467 | 3 |
| 8 | 5,708,728 | 586,398 | 10 |
| 4 | 44,908,544 | 5,239,685 | 12 |
| 2 | 355,991,552 | 49,503,558 | 14 |

Unlike `四边形大宗`, this scene has walls: palace walls, platforms,
and roofs are solid 16^3 volumes, and 20,467 pages close on every face.
The report proposed evaluating 8-block cells because the closed-cell share
rose from 3 to 10 percent and the absolute count rose 29 times between
16 and 8. The 8-to-4 and 4-to-2 changes added less to that share. These
counts did not measure a frame-time benefit or account for the larger graph.
The tested production graph remained at 16; the first residency run follows.

#### First residency run, zoom 1, 512 MB, 2026-12-03

| Metric | Value |
| --- | ---: |
| Pages with geometry | 253,382 |
| Frustum (zoom 1 is the whole world) | 253,382 |
| **Occluded by the page search** | **8,661** |
| Wanted after the search | 244,721 |
| Resident | 3,840 (245 MB) |
| Load to a stalled budget | 201 s |
| Frame p50 during load | 2,821 ms |

The search rejected 8,661 pages before requests were issued. Unlike
`四边形大宗`, this run reported 20,473 wall pages; the earlier closed-cell
diagnostic recorded 20,467. The archive does not resolve that count difference.
The 785 s diagnostic and session construction exercised the page graph in
different timing contexts.

Page selection dominated loading, rather than meshing or GPU work.
The staged timing splits the first frame's 35 s three ways: parse plus
materials 11.1 s, `PageMesher::new` 8.8 s (the `SceneBlockView` page
index over 729,088 pages and `PaletteTables` over 122 regions), and
`session new` 11.5 s (`PageGraph::new` over 477 million blocks and two
arena allocations). Then each frame is 2.8 s, and the per-frame split
is unambiguous:

| Per frame, 32 pages loaded | Time |
| --- | ---: |
| `desired_pages`: frustum test, occlusion search, distance sort over 253,382 pages | **2,800 ms** |
| mesh and encode, 32 pages | 20 ms |
| upload and bookkeeping | 3 ms |

Meshing is 0.6 ms per page here, faster than `000001` because the pages
are smaller; the arenas grow once and hold 64 MB; the card is idle.
Ninety-nine percent of the frame is spent deciding which pages to want,
and on a still camera that decision is the same every frame. The cost is
three viewport tests per page (one in `page_cull`, one per BFS step, one
in the filter) at eight `project` calls each, over a quarter of a
million pages, then a sort of the 244,721 that pass. On `000001` (2,744
pages) this was inside the frame's CPU time and was never measured.
The subsequent experiment cached selection per camera and recomputed it when
the camera changed. Specification:
`tasks/residency-selection-cache-spec.md`.

#### Selection cache, 2026-12-03

Same command on both commits: zoom 1, 512 MB, 6 load frames, trace on.

| Load frame | Select before | Select after | Mesh | Upload |
| --- | ---: | ---: | ---: | ---: |
| 1 | 2,840 ms | 2,817 ms | 22 ms | 2 ms |
| 2 | 2,870 ms | **0.01 ms** | 24 ms | 3 ms |
| 3 | 3,026 ms | **0.01 ms** | 22 ms | 3 ms |
| 4 | 2,901 ms | **0.02 ms** | 18 ms | 2 ms |
| 5 | 2,849 ms | **0.02 ms** | 18 ms | 2 ms |
| 6 | 2,864 ms | **0.03 ms** | 20 ms | 3 ms |

`loadMs` for the six frames: 17,535 ms before, 2,976 ms after. The first frame recomputed selection; later frames at the fixed camera used
the cache. Selection time fell from 2.8 seconds to tens of microseconds. The spec's criterion was
under 1 ms; the stale scan it expected to cost 0.2 ms at 3,840 resident
pages costs almost nothing at 192, which is what six frames hold.

The cache retained both ordering and membership. Caching only the ordered
vector would have left
`prepare_pages` rebuilding the membership set from it every frame: a
244,721-key reconstruction estimated to cost nearly 10 ms. The set is
cached with the vector and the cull, as three `Arc`s. The missing count
is one invariant on every frame, wanted minus resident-and-wanted minus
loaded, which replaced a scan of the whole wanted list after the load
loop.

The small-scene comparison measured `000003` at 512 MB in 688 ms versus
836 ms before, and `000001` in 1,843 ms versus 1,644 ms. The report treated
both differences as noise; both recorded `selectionRecomputes` 1.

The report identified a possible converged-frame cost in the load loop's
scan over `desired`: 244,721 `contains_key` lookups, estimated
at 5 to 12 ms, outside the `select_us` window. The bench's steady-state
pass does not reach a converged frame at 512 MB (the budget holds 192
of 244,721 pages), so that 5-to-12 ms estimate was not measured. The report identified it as a
possible residual cost if a converged still frame exceeded 1 ms.

### Compact-shader UV and cutout defects, 2026-12-04

A window-side channel-packing error caused a blue tint: softbuffer expected
one numeric `0x00RRGGBB` `u32` per pixel, but the blit packed RGBA bytes in
order and placed red in the low byte. That error was corrected in the window.

The investigation also found two compact-shader defects. Existing tests did
not exercise textured cutout geometry on this path: textured parity used
offline instances, while cutout parity was untextured with alpha 255.

UV corner ordering: `corner_uvs` in `compact.rs` orders the UV corners by
index: 0 is (u0, v0), 1 is (u0, v0+dv), 2 is (u0+du, v0+dv), 3 is
(u0+du, v0). Both shaders instead picked the UV step from the position
sign table, which says which tangent extreme a corner sits at. The two
orders agree only on -Z, so the other five face groups drew a rotated
texture. Measured on a lone block with an opaque asymmetric texture at
yaw 0, elevation 30: max channel delta 140 over 1,886 pixels before,
zero after.

Cutout flag decoding: the record stored it in bit 3, outside the
face-group code (`PACK_NORMAL` occupies bits 0..=2), but both shaders tested
bit 0. So the alpha test never ran on -X/-Y/-Z: a leaf's transparent
texels wrote depth and hid whatever was behind them. On +X/+Y/+Z it ran
on every quad. A render test cannot see this when nothing is behind the
quad, because a fragment written with alpha 0 looks the same as a
discarded one; the guard is a unit test that compares the shaders' flag
constants with the record packing.

`compact.wgsl` and `instanced.wgsl` both had both defects, so both
interactive GPU paths were affected. The offline GPU path and CPU path were unaffected. Offline GPU rendering used
`instance.wgsl`, with four UVs per vertex and the layer in the low two bits of
`flags`; the CPU path did not use these GPU shaders.

These defects invalidated the earlier broad claim that every drawn pixel was
correct. They affected textured faces and cutout depth on the interactive
compact path, not the offline paths. The 2026-12-04 fixes were covered by
`gpu_compact_cutout_alpha_test_matches_cpu_on_every_face` (eight
cameras over all six faces) and by the constant guard.

### Preview revisits, incomplete stills and camera movement, 2026-12-05

The debug window keeps off-screen pages resident until a wanted page needs
space. The eviction counter measures allocation pressure. Missing pages count
only the current selection, so the resident count can exceed the wanted count.
The window allows 8 ms of page building per update, checked between pages.
One expensive page can exceed that time. A full exterior orbit with the same
pivot reuses the selection while the entire traversal volume stays on screen.

When a still exceeds the cache, the window retains the last displayed image
and renders every selected page in batches. The first pass fills opaque color
and depth. The second draws the pages containing translucent geometry against
the completed depth and composites once. Moving the camera cancels that still.
This costs additional meshing time and one 736 KiB GPU upload buffer. It leaves
the resident working set available for the next camera move.

For the release bench use `1280 720 1 512 200` after the scene and jar paths
for `vss`, and `1280 720 1 512 4` for the two large scenes. The jar used here
was `26.2-Fabric.jar` on a GTX 1650 SUPER. `BLOCKSCOPE_RESIDENCY_ORBIT=1`
adds 24 frames with two degrees of yaw per frame including readback.
`BLOCKSCOPE_RESIDENCY_REFINE=1` writes the full still to `out-full-preview.png`.
The four-frame run measures early loading, so its orbit is a partial view.

At 512 MiB `000001` stopped at 121 of 2,744 wanted pages. A full still finished
all 2,744 in about one minute using the same resident set. `vss` fits all 4,894
pages and the zoom return uploads zero. The revised Forbidden City startup reused
the mesher's occupied-page index and sampled boundary faces for the occlusion
graph. On this host its first selection fell from 3,959 to 184 ms and its
first 32-page frame from 38.3 to 19.4 s, including parsing and materials.
The page index plus palette setup fell from 9.02 to 1.69 s, and session
creation from 11.84 to 1.76 s.

| Scene | Camera orbit p50 | Camera orbit p95 | Coverage during orbit |
| --- | ---: | ---: | --- |
| `vss` | 20.1 ms | 23.9 ms | Fully resident |
| `vss`, 4x zoom | 27.2 ms | 31.0 ms | Cropped viewport, 3,606 pages at starting yaw |
| `000001` | 28.8 ms | 31.8 ms | Budget limited |
| Forbidden City | 17.7 ms | 23.2 ms | Early page loading |

The final `000001` refinement took 51.3 s. The Forbidden City refinement
took 122.4 s for 244,721 wanted pages and finished with zero missing.
The separated-layer regression
removes the stone, ice and stained glass in turn and checks that each changes
the same output pixel. The local softbuffer display composites straight-alpha
readback over black. PNGs retain their alpha channel.

Forcing both draw paths on the fully resident `vss` camera gave identical
alpha at all 921,600 pixels. Eight pixels differed by more than five RGB
levels between the compact resident draw and the streamed full-record draw.
The fresh window capture and the resident image after zooming away and back
were byte-identical in all four channels.

### RAM-backed geometry during camera movement

In this later experiment, the local window built encoded opaque, cutout, and
translucent page records once in host memory. The GPU retained pages within
its geometry budget. Camera frames drew resident geometry directly and uploaded
visible ranges from remaining host pages through a reusable vertex buffer.
Both sources completed opaque depth before translucent accumulation and
compositing. During preparation, the window accepted camera movement and drew
available pages. Prepared frames required no mesh builds.

For frames with at least 128 MiB of opaque records outside the cache, the
renderer draws depth bands front to back. An 8-pixel tile stores the farthest
depth across all of its pixels. The current-frame depth may reject an entire page
only when every tile across its projected geometry bounds hides its nearest
point. An uncovered pixel or an equal depth keeps that page. The previous
frame's occlusion results guide cache replacement. A new view always tests
visibility again. The stream buffer and its origin uniforms reserve up to
8 MiB of the geometry budget. Queue staging is throttled across submissions,
including initial cache promotion. Cache growth accounts for both the old
and new buffers during a copy and retires earlier copies before growing again.

Set `BLOCKSCOPE_RAM_GEOMETRY_MB=16384` to benchmark this path with
`page_residency_bench`. After the file and jar paths pass `1280 720 1 512 12`
for 12 moving frames and a 512 MiB requested budget. Each frame advances yaw
by three degrees and includes a full readback. The bench fails if a prepared
frame omits wanted geometry or calls the mesher. The upload counter measures
submitted vertex payload. Driver copies, uniforms and framebuffer readback
are outside that figure.

GTX 1650 SUPER, 1280x720, `26.2-Fabric.jar`, zoom 1. The automatic geometry
cache ceiling on this machine was approximately 1.35 GiB after reserving the
stream buffer. The bench prepared all pages before starting its orbit timer.

| Scene | Host geometry | Initial geometry build | Moving frames | Upload/frame p50 | Full frame p50 / p95 |
| --- | ---: | ---: | ---: | ---: | ---: |
| `vss` | 140 MiB | 0.9 s | 24 | 0 | 18 / 19 ms |
| `000001` | 8.09 GiB | 31.5 s | 12 | 1.03 GiB | 326 / 428 ms |
| Forbidden City | 10.74 GiB | 81.1 s | 6 | 5.33 GiB | 2,468 / 2,537 ms |

The subsequent 2026-12-06 native-window comparison is recorded in
[interactive latency results](https://github.com/Linvin-1233/Blockscope/blob/main/docs/interactive-latency-results.md#large-scene-extension-2026-12-06).
In that run `vss` is fully resident under the default working-set cap, while
an explicit 512 MiB request retains only part of it because arena capacities
and growth-copy peaks exceed the resident record charge. The historical
zero-upload row above must not be applied to that smaller-cache window run.

Every measured camera completed with zero missing pages and zero meshing.
With a 512 MiB requested cache, the final `000001` run took 377 ms p50 and
uploaded 1.25 GiB/frame. In the same 512 MiB orbit, streaming all candidate
pages without the depth probes or hot-page hints took 1,231 ms p50 and
uploaded 3.90 GiB/frame. A 32 MiB native-window drag on `vss` retained 922
of 4,894 pages in GPU cache and uploaded 57.8 MiB for the new camera.

The first and last camera captures had identical alpha to the reference
captures. For `000001` two pixels at the first camera differed by more than
five RGB levels from the 512 MiB run without depth probes, and zero at the last
camera. The corresponding Forbidden City comparison against the 512 MiB
depth-banded run differed at one pixel at each camera. These are full-scene
frame timings. They include selection, depth probes, staging, drawing and
readback, so they cannot isolate PCIe link time.
