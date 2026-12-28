---
title: "Interactive geometry and culling"
description: "Compact geometry, block-state instances, transparency, and visibility tests in November 2026."
---

This archive records the November 2026 versions tested with
`GpuFrameSession::new_interactive`. Layout rules, implementation status, and
recommendations refer to those versions, not current defaults. GPU timestamps
covered drawing passes, not PNG export; adapters without timestamp queries
reported `wall_clock`. The reference-host specification below identifies the
measurement source, not the reader's hardware. Current methodology is in
[Measuring frames](/performance-interactive); subsequent experiments are in
[Page residency](/performance-interactive-history).

## Method

```bash
cargo run --release -p blockscope-cli --features gpu --example frame_session_bench -- \
  fixtures/private/<scene>.litematic [--jar <client.jar>] \
  [--width 1920 --height 1080 --frames 120] [--camera-script <path>]
```

Every frame is `render_frame_no_readback` followed by `wait_for_gpu`. GPU time
comes from four timestamp slots: opaque pass begin/end, translucent pass
begin/end. Results are resolved at the end of the frame and read at the start
of the next, so each row reports the previous frame's GPU time. p50 and p95
are over all frames. The benchmark opened a temporary session before measurement to warm atlas
construction and shader compilation, then ran
`auto` (whatever admission picks), the compact arena forced, the block-state
layout forced, and instanced WBOIT. A forced layout that exceeds the budget is
refused with its byte count, which is itself the measurement.

Reference host: Windows 11, Ryzen 5 5500, NVIDIA GTX 1650 SUPER 4 GB (DXGI
reports 3,930 MB, 60% working set 2,358 MB), D3D12, 1 ns timestamp
granularity, 12 mesh threads, release build. The adapter's
`min_uniform_buffer_offset_alignment` is 64.

## Compact arena

Every opaque/cutout quad is encoded once at session construction. Quads that
are axis-aligned on the 1/16 grid inside one region become a 32-byte
`CompactQuad`; everything else keeps the 92-byte full record in a global
fallback buffer. The three color-only opaque/cutout cases below recorded no fallback quads.
This result does not imply that textured models or fluid surfaces always
qualify.

| Scene                |     Quads | Resident before | Resident after | Ratio | Fallback |
| -------------------- | --------: | --------------: | -------------: | ----: | -------: |
| `000002` color       | 2,301,567 |         201.9 MB |         70.2 MB |  2.87 |        0 |
| `2w...` color        | 10,562,942 |         931.2 MB |        322.4 MB |  2.89 |        0 |
| `000001` color       | 87,884,623 |        ~7,444 MB |      2,609.6 MB |  2.85 |        0 |

`000001` does not fit the 2.30 GB working set of the 4 GB card even after
compaction. The admission check refuses the session with
`BACKEND_UNAVAILABLE` and the exact byte count instead of overcommitting. An
8 GB card would offer a larger nominal budget, but this experiment did not
measure admission on that hardware.

## Frame time, 2026-11-28

`000002` is a solid `370^3` material cube, color-only, 1,846 translucent
quads. `2w...` is a `2050 x 2 x 2562` flat terrain, color-only, 100,622
translucent quads. Both are stress scenes; neither is a typical hollow build.

### `000002` color, 1920x1080, 120 frames, orbit

| Session          | Frame p50 | Frame p95 | GPU frame p50 | GPU opaque p50 | GPU translucent p50 | Visible quads | Regions |
| ---------------- | --------: | --------: | ------------: | -------------: | ------------------: | ------------: | ------: |
| sorted (warm)    |   3.10 ms |   4.16 ms |       2747 us |        2675 us |               63 us |     1,150,494 | 24/24   |
| instanced WBOIT  |   3.16 ms |   4.04 ms |       2752 us |        2681 us |               61 us |     1,150,494 | 24/24   |

720p measures within 1% of 1080p (2761 us vs 2747 us GPU frame). The scene is
geometry-bound, not fill-bound. With 1,846 translucent quads the two
strategies are indistinguishable.

### `2w...` color, 1920x1080, 60 frames, orbit

| Session          | Frame p50 | Frame p95 | GPU frame p50 | GPU opaque p50 | GPU translucent p50 | Visible quads | Regions |
| ---------------- | --------: | --------: | ------------: | -------------: | ------------------: | ------------: | ------: |
| sorted (warm)    |  31.48 ms |  47.27 ms |      28,840 us |       12,765 us |           15,938 us |     5,281,471 | 99/99   |
| instanced WBOIT  |  14.12 ms |  15.12 ms |      13,286 us |       12,765 us |              511 us |     5,281,471 | 99/99   |

The GPU-timed result differed from the earlier wall-clock comparison in
`tasks/3d-interactive-engine-feasibility.md`, which included readback and
reported instanced WBOIT as slower (46 ms vs 37 ms). Here, both opaque passes
reported the same microsecond value. The translucent pass measured 511 us
with WBOIT versus 15,938 us with the sorted path, a 31x difference.
Wall-clock p95 decreased from 47 ms to 15 ms. The two studies measured
different timing scopes and cannot establish a direct regression or reversal.

The 15.9 ms is GPU time, not CPU projection. `draw_parts` creates a fresh
vertex buffer per translucent batch every frame through `create_buffer_init`,
and the timestamp bracket around it includes those uploads and submits. The sorted-path bracket therefore included upload and allocation-related queue
costs, not just shader execution; it did not isolate CPU sorting time. The same effect appears at small scale on the parity scene, where 10
translucent quads cost 1,194 us against 8 us for 30 opaque quads.

## Block-state layout, 2026-11-28

The block-state instancing layout (`tasks/block-state-instancing-spec.md`)
shares one geometry table per block state and places blocks with a 16-byte
record per visible quad. It was motivated by a spike that predicted 2,411 MB
of compact arena against 150 MB for state plus instances on `000001`. The
measured result is different in two ways that matter.

### Resident-byte estimates and measurements

The spike charged every block 16 bytes and assumed every state could be
instanced. Neither holds. WebGPU has no per-instance divisor, so the vertex
buffer must hold one record per (block, visible quad) pair, not per block.
And only states whose model quads are all axis-aligned on the 1/16 grid can
be instanced; everything else stays on the arena as a full record.

| Scene | Eligible states | Arena-only states | Instanced quads | Arena-only quads |
| --- | ---: | ---: | ---: | ---: |
| `000001` color | 23,695 / 23,815 | 120 | 77.0M | 2.0M |
| `000001` textured (26.2 jar) | 8,532 / 23,815 | 15,283 | 31.5M | 87.2M |
| `2w...` color | 63 / 63 | 0 | 10.7M | 0 |

With textured models, 15,283 of `000001`'s 23,815 states were arena-only
because of geometry eligibility, including off-grid fluid, plant, and rotated
models. The earlier 73% summary describes approximately the arena-only quad
share (87.2M of 118.7M), not the state share. The
state layout then falls back to the arena for most of the mesh and needs
11.2 GB; it is refused. The spike's 150 MB figure was a color-only result.

| Scene | Arena candidate | State candidate | Budget | Admission |
| --- | ---: | ---: | ---: | --- |
| `000002` color | 70.2 MB | 39.7 MB | 2,358 MB | arena |
| `2w...` color | 322.4 MB | 178.4 MB | 2,358 MB | arena |
| `000001` color | 2,482.6 MB | 2,308.5 MB | 2,358 MB | state (only fit) |
| `000001` textured | n/a | 11,173.7 MB | 2,358 MB | refused |

### GPU-time comparison

Byte counts do not predict this. The instanced shader reads its record
through raw `u32` storage words and walks the per-instance visibility mask
to find the AO byte, roughly 14 storage reads per vertex. The arena reads a
`CompactQuad` through native vertex attributes.

| Scene, 1920x1080 | Arena opaque p50 | State opaque p50 | Arena GPU frame | State GPU frame |
| --- | ---: | ---: | ---: | ---: |
| `2w...` color, 100% instanced | 12.3 ms | 71.6 ms | 28.7 ms | 71.9 ms |
| `000002` color, 720p | 2.7 ms | 37.6 ms | 2.7 ms | 37.7 ms |
| `000001` color, 720p | refused | 857 ms | n/a | 4,065 ms |

On `000001` the frame is dominated by 8.9M translucent quads on the CPU
sort path (3.2 s), not by the opaque layout; neither layout makes that
scene interactive without changing translucency.

### Historical admission rule

The tested policy selected the arena whenever it fit the working set and used
the state layout only when the arena did not fit. `choose_layout` encoded this
priority rather than selecting the smallest byte count. Admission checked the
layout actually selected for upload; a forced-arena session on `000001` was
refused with its byte count.

## Greedy meshing, 2026-11-29

`--greedy-mesh` merges coplanar faces with identical material and lighting.
It predates this work and is off by default. Measured through the arena at
the same cameras (`--greedy` on the bench; structured output is off):

| Scene | Quads before | Quads after | Resident | Arena opaque p50 | With WBOIT |
| --- | ---: | ---: | ---: | ---: | ---: |
| `000002` color, 1080p | 2.30M | 1.91M (-17%) | 58.1 MB | 2.3 ms | not run |
| `2w...` color, 1080p | 10.66M | 5.51M (-48%) | 165.1 MB | 8.0 ms | 7.0 ms, 124 fps |
| `000001` color, 720p | 87.9M | 87.8M (-0.1%) | 2,506 MB, refused | n/a | n/a |

Greedy meshing reduced geometry on terrain and large flat surfaces. A material
catalog with few identical neighbouring states offered little merge
opportunity; `000001` recorded only a 0.1% quad reduction.

### Conclusions and recommendations at the time

The reported 6-9x state-layout gap was a summary of selected comparisons,
not a bound across all rows above.

- The compact arena remained the default interactive layout. It is faster
  than the state layout on every measured scene and its byte cost is 1.7x
  the state layout's, not 16x.
- The state layout is a fallback for scenes the arena cannot hold, and
  only for color-only or simple-geometry scenes where most states are
  eligible. For textured catalogs most states are ineligible and the
  layout cannot help.
- Greedy meshing approximately halved quads in the measured terrain. The report
  recommended it as a default for flat or repetitive interactive builds. It is a mesh-time option and
  composes with either resident layout.
- Two untested candidates were proposed to reduce the state layout's GPU gap:
  precompute the AO byte offset into the instance record to remove the mask
  walk, and bind the state table as a storage-friendly layout (48-byte
  records) to replace raw word decoding. Neither had been tested; no reduction of the reported 6-9x
  gap was established.
- The report recommended instanced WBOIT as the default interactive translucent
  path rather than an opt-in baseline. The earlier recommendation to evaluate
  Sodium-style per-page sorting first had used wall-clock measurements.
  WBOIT avoided per-frame CPU sorting; this was not a claim that the complete
  frame required no CPU work.
- A hollow textured build had not been measured at this stage. `000001` is 99.987% non-air
  by `inspect` and is treated here as a solid stress cube; the 60 fps claim
  for typical builds remains unverified until a hollow fixture is benchmarked.
- Dynamic uniform offsets are padded to the device alignment. A 16-byte
  stride passes every test with up to four regions and fails D3D12 validation
  on the fifth; the regression test uses eight regions.

## Compact WBOIT, 2026-11-29

The experiment followed `tasks/compact-wboit-spec.md`. Its WBOIT baseline
stored translucent quads as 92-byte `GpuQuad` records in one global buffer
without culling. The compact version used the opaque layer's `qualify` rule
to encode eligible quads as 32-byte `CompactQuad`s in per-region arenas.
Six compact WBOIT pipelines applied region and face-group culling.
The `fs_wboit` weight and composite were unchanged; packing and submission
changed, not the blending algorithm.

| Scene | Translucent quads | Compact | Fallback | Bytes before (92 B) | Bytes after | Ratio |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `2w...` color | 100,622 | 96,479 (95.9%) | 4,143 (4.1%) | 8.8 MB | 3.3 MB | 2.66 |
| `000001` color | 8,876,533 | n/a (refused) | n/a | 778.8 MB | 270.9 MB if all compact | 2.88 |

`2w...` was a color-only scene whose translucent layer was water. The run
recorded 95.9% compact and 4.1% fallback quads. Fallback records retained
92 bytes and used the full-record WBOIT pipeline. The archive's original
attribution of this split to flat versus sloped water was not independently
verified; eligibility constraints are detailed under “Water and the compact
record” below.
`000001`'s split was not measured because its session is refused before
upload; the 270.9 MB figure is the all-compact lower bound.

### `2w...` color, 1920x1080, 60 frames, orbit

| Session | Frame p50 | Frame p95 | GPU frame p50 | GPU opaque p50 | GPU translucent p50 | Visible quads | Regions |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| sorted (auto)    | 81.14 ms | 123.51 ms | 53,755 us | 13,830 us | 35,194 us | 5,281,471 | 99/99 |
| compact WBOIT    | 14.74 ms | 16.27 ms | 13,537 us | 13,344 us | 184 us | 5,331,769 | 157/157 |

The spec's criterion was that compact records must not regress the fast
scene: translucent under 2x of the 92-byte baseline's 511 us, so under
1,022 us. The measured result was 184 us, 0.36x of the baseline, reproduced exactly
across two runs. The compact path is faster than the record it replaced,
for two reasons: a `CompactQuad` is 32 bytes of vertex fetch against 92,
and the per-region draw loop skips back-facing face groups and off-screen
regions instead of submitting every record. The 184 us bracket includes
the fallback pass (4,143 records here) and the composite.

`total_regions` is 157 because the translucent arena has its own regions
(58) indexed separately from the opaque arena's 99; water is present only
where the terrain holds it. `visible_p50` 5,331,769 is opaque 5,281,471
plus 50,298 translucent quads after face culling (about half of 100,622,
as expected for an axis-aligned layer seen from one side).

The sorted row's translucent p50 (35.2 ms) is higher than the 15.9 ms
recorded on 2026-11-28. That path allocates a fresh vertex buffer per
batch per frame and its cost is dominated by allocator jitter, which the
p95 of 90 ms shows. The comparison that matters is against the recorded
511 us WBOIT baseline, which is a like-for-like change of packing.

### `000001` color, 1280x720: refused on 4 GB

| Candidate | Opaque bytes | + translucent (32 B) | Total | Budget |
| --- | ---: | ---: | ---: | ---: |
| state layout | 2,308.5 MB | 270.9 MB | 2,579.4 MB | 2,358 MB |
| compact arena | 2,507.2 MB | 270.9 MB | 2,778.1 MB | 2,358 MB |

The bench refuses the WBOIT session before the first frame:

```
wboit refused: BACKEND_UNAVAILABLE: state layout needs 3070329042 bytes,
60% VRAM budget is 2472542208
```

The all-compact estimate reduced translucent storage from 778.8 MB to a
270.9 MB lower bound; the actual fallback split was not measured.
The 2,308.5 MB state-layout candidate was below the 2,358 MB budget, but its
remaining space could not hold that translucent lower bound. The compact
opaque arena alone exceeded the budget. The proposed 221 MB headroom was
therefore unavailable. The table's roughly 2.6 GB state-layout geometry
estimate does not reconcile with the admission byte count above, and the
archive provides no complete breakdown of the difference. Neither figure
establishes a minimum card size or successful admission on an 8 GB card.
No translucent-pass timing was obtained for `000001` WBOIT. The sorted path
reported 4.85 s p50 (`auto gpu_us translucent_p50=4848765`); that was a baseline,
not a measured compact-path result.

### Water and the compact record

Compact eligibility depends on the emitted geometry, not the block's name.
`qualify` requires `QuadPositions::Grid`, exact 1/16 coordinates, and an
axis-aligned rectangle; it rejects `QuadPositions::Float`. A resting source
surface at 8/9 block height and sloped flowing surfaces can therefore require
92-byte fallback records. The historical `2w...` run recorded 95.9% compact
and 4.1% fallback water quads. That split does not establish that every flat
water surface qualifies; the current source confirms the eligibility rule,
not the cause of the historical distribution. The
`stone_scene` parity test is the extreme case: all ten of its water
quads are fallback, and the WBOIT image is still byte-identical to the
sorted path. A unit test
(`fluid_surface_quads_do_not_qualify_but_full_cube_translucent_quads_do`)
pins the behaviour for water against ice and glass, which are translucent
full cubes and always qualify.

### `000001` admission limit on the 4 GB card

The spec's success criterion was "translucent pass under 500 ms on
`000001` color". That target was not measured on this card because the combined resident
allocation failed admission. Admission picks the state layout at 2,308.5 MB of a
2,358 MB working set (`state_smaller=true`); the opaque layer alone uses
98% of the budget. The compact translucent arena adds 270.9 MB
(8,876,533 x 32 B), so the WBOIT session needs 3,070,329,042 bytes and is
refused with that count. The translucent fallback split for `000001` was
not measured, because the session is refused before upload; the 270.9 MB
is the all-compact lower bound.

Compact packing reduced translucent storage but did not make the complete
session fit. The 2,507 MB arena candidate exceeded the 2,358 MB budget;
the 2,308 MB state candidate was below it but left insufficient space for
the translucent layer. The sorted session could open; the additional
resident WBOIT geometry caused admission to fail.

For reference, on the same run the CPU-sorted `auto` session (the only
one that opens) reported `translucent_p50=4,848,765 us` of a
`frame p50=6,666,795 us` GPU frame: 73% of the frame in translucency,
compared with 79% quoted in the earlier specification. That is the figure the compact
WBOIT path is expected to replace once a card can hold the scene.

### Measured outcome

- Compact WBOIT improved the measured storage and pass time relative to the
  92-byte baseline: 2.66x fewer translucent bytes on `2w...` with 4.1% on
  the fallback, 0.36x the translucent pass time, same image. The old
  `instance::encode_translucent_page` and `backend::draw_wboit_instances`
  are removed.
- `000001` did not become interactive on 4 GB. The combined opaque and
  translucent resident allocation exceeded the working-set budget.
- Byte parity with the CPU-sorted path holds on single-layer translucent
  scenes (the weight cancels in the composite). It is asserted in the
  tests rather than only the 15 percent tolerance.
## Culling, 2026-11-29

Layer 2 of `tasks/interactive-framerate-layers-spec.md`. Interactive
sessions in this build constructed a page graph at open and culled pages per frame on the
CPU before any region is submitted. The image at a given camera is
unchanged; the GPU tests compare the culled session against the flat
offline path byte for byte.

### Traversal and visibility rules

- Pages are 16^3 blocks. For every page that holds blocks the graph
  stores a six-bit mask of the faces that are solid walls of opaque full
  cubes. A face is closed only when all 256 blocks along it are opaque
  cubes; any other block, air included, opens it.
- Per frame, the pages whose projected box overlaps the viewport are the
  frustum set. A breadth-first search then starts from the region faces
  the camera looks into (a parallel ray enters through those) plus the
  camera's own page, steps across open faces only, and marks every page
  it enters as visible. A page is travelled through only when the face it
  was entered by is open, so a wall is seen but not crossed.
- A region is skipped when every one of its mesh pages was rejected.
  Pages the graph does not know (entity geometry) are never culled.
- A camera with neither `camera_target` nor `camera_zoom` frames the
  whole scene and skips the search: every frustum page is drawn and
  `pagesOccluded` is 0, as the spec requires.

This is the section-graph traversal Sodium uses, reimplemented from its
described behavior (`tasks/3d-interactive-engine-feasibility.md`). Two
details differ from a literal port and both exist to keep the image
byte-identical. First, the search is seeded from the region boundary,
not only from the camera's page: the renderer is orthographic, so a
ray does not start at the camera but at the scene's near faces, and a
camera inside a solid enclosure would otherwise hide everything beside
it. Second, per-face openness replaces a whole-page "solid" flag: a
page with a one-block doorway or a layer of glass is not a wall, and a
page flag would wrongly hide what is seen through it.

### Statistics

`RenderStatistics` reports `pagesTotal`, `pagesFrustum`,
`pagesOccluded`, and `pagesDrawn`, counted over the pages the mesh drew
geometry for. A fully enclosed page has no quads after meshing and is
not counted; counting it would report the mesher's own work as culling.

### Measurements

Same host and method as above; 1920x1080, 60 frames, release build,
`auto` session (admission picks the arena on both scenes). The zoomed
runs use `--camera-script` with `45,30,4` (yaw, elevation, zoom) and,
where noted, a target `45,30,4,24,24,24`.

| Scene, camera | Pages total | Frustum | Occluded | Drawn | Regions drawn | GPU frame p50 | GPU opaque p50 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `000002` color, auto-fit orbit | 13,824 | 13,824 | 0 | 13,824 | 24/24 | 3,493 us | 3,405 us |
| `000002` color, zoom 4 | 13,824 | 6,330 | 33 | 6,297 | 22/24 | 3,868 us | 3,776 us |
| `000003` color, auto-fit orbit | 4,232 | 4,232 | 0 | 4,232 | 16/16 | 1,804 us | 1,744 us |
| `000003` color, zoom 4 | 4,232 | 1,938 | 112 | 1,826 | 16/16 | 1,806 us | 1,746 us |
| `000003` color, zoom 4, corner target | 4,232 | 2,506 | 15 | 2,491 | 12/16 | 1,225 us | 1,165 us |

`000003` is a 256 x 256 x 1024 column of 17 opaque materials; `000002`
is the 370^3 material catalog.

### Measurement interpretation

- Page culling preserved the checked images but did not reduce frame time in this build. Every
  GPU frame above is byte-identical to the unculled path (checked on
  `000003` at six cameras and in the test suite), and the search
  rejects pages on every zoomed camera. But the compact arena draws
  whole regions, and a region is skipped only when all 16 x 4 x 16 of
  its pages are hidden, which needs a solid mass at least 528 x 192 x
  528 blocks. Neither fixture has one. The GPU time changes in the
  table come from the region frustum test that already existed
  (24 to 22 and 16 to 12 regions). Page culling pays off when pages
  are the draw unit, which is layer 3.
- The solid stress cubes had little remaining drawable geometry to occlude. On `000003` the search
  rejects 12,152 of 16,384 graph pages at yaw 0, but those pages have
  no mesh geometry: the mesher already removed every enclosed face.
  Only 15 to 112 drawable pages are hidden, under 3%. The culling is
  a candidate for hollow builds, sealed rooms, and interiors, but these private
  fixtures did not measure that benefit.
- `000002` was not a solid cube at the page level. Five of its 1,024
  materials (examples: `blue_ice`, `dried_kelp_block`, `muddy_mangrove_roots`)
  are not opaque full cubes, and they are scattered through 13,173 of
  its 13,824 pages, a median of 20 such blocks per page. Each opens the
  faces it touches, so the search travels through nearly every page and
  only 33 are hidden. That is the right answer for that scene.
- Zoom increased pixel coverage and frame time on `000002`. At zoom 4 each quad covers 16
  times the pixels; the GPU frame rises from 3.5 to 3.9 ms even with
  two fewer regions. Culling cannot address that.
- The search itself is cheap: 13,824 pages with a 2D projected-box test
  each and a BFS over the air around the cube run inside the frame's
  CPU time with no measurable change to `setup_ms` or frame p50 on this
  host.

### Known limits

- The opaque-full-cube predicate resolves through `ColorBlockCatalog`.
  A textured session whose resource pack gives a block a different
  shape than the color catalog assumes could see the graph disagree
  with the mesher. Pass a predicate built from the mesh's own catalog
  when that matters; `PageGraph::new` takes one.
- The frustum predicate must be an intersects-viewport test on the page
  box. A stricter filter can remove the air the search travels through
  and hide a visible page; `cull.rs` documents this and a unit test
  pins the behavior.
- Translucent pages are still projected and drawn regardless of the
  search, so a page counted as occluded may still emit translucent
  quads. Translucency is layer 1's scope.
