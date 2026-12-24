---
title: "Interactive Pipeline Performance"
description: "Historical GPU timestamp, compact geometry, culling, residency, and full-scene interactive pipeline measurements."
---

For the local window's GPU surface presentation and background preparation
upgrade, including before/after frame and event scheduling measurements, see
[interactive latency results](https://github.com/Linvin-1233/Blockscope/blob/main/docs/interactive-latency-results.md). The historical
measurements below retain their original GPU/offline timing contracts.

For the subsequent complete-frame `vss` and `000001` experiments, command reuse,
geometry upload copying and discarded depth reduction, see
[residency frame-time results](https://github.com/Linvin-1233/Blockscope/blob/main/docs/residency-framerate-results.md).

This page records the interactive GPU path: the compact region arena drawn by
`GpuFrameSession::new_interactive`, measured with per-pass timestamp queries.
It is separate from [performance baselines](/performance) because the measurement
contract is different. Offline numbers are wall-clock including readback;
interactive numbers here are GPU time from `TIMESTAMP_QUERY`, with a
`wall_clock` fallback on adapters without it.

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
are over all frames. The bench opens one throwaway session first so atlas
construction and shader compilation never land on a measured pass, then runs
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
fallback buffer. Across every fixture measured so far the fallback count is
zero: real block geometry always qualifies.

| Scene                |     Quads | Resident before | Resident after | Ratio | Fallback |
| -------------------- | --------: | --------------: | -------------: | ----: | -------: |
| `000002` color       | 2,301,567 |         201.9 MB |         70.2 MB |  2.87 |        0 |
| `2w...` color        | 10,562,942 |         931.2 MB |        322.4 MB |  2.89 |        0 |
| `000001` color       | 87,884,623 |        ~7,444 MB |      2,609.6 MB |  2.85 |        0 |

`000001` does not fit the 2.30 GB working set of the 4 GB card even after
compaction. The admission check refuses the session with
`BACKEND_UNAVAILABLE` and the exact byte count instead of overcommitting. An
8 GB card fits it.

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

This is the clearest result so far and it reverses the earlier finding in
`tasks/3d-interactive-engine-feasibility.md`, which recorded instanced WBOIT
as slower (46 ms vs 37 ms). That comparison was wall-clock including readback.
Under GPU time the opaque passes are identical to the microsecond, and the
translucent pass is **511 us with WBOIT against 15,938 us with CPU sorting**,
a 31x difference. Wall-clock p95 drops from 47 ms to 15 ms because the CPU
sort's jitter is gone.

The 15.9 ms is GPU time, not CPU projection. `draw_parts` creates a fresh
vertex buffer per translucent batch every frame through `create_buffer_init`,
and the timestamp bracket around it includes those uploads and submits. The
sorted path is therefore not "CPU-bound"; it is allocation-bound on the GPU
side. The same effect appears at small scale on the parity scene, where 10
translucent quads cost 1,194 us against 8 us for 30 opaque quads.

## Block-state layout, 2026-11-28

The block-state instancing layout (`tasks/block-state-instancing-spec.md`)
shares one geometry table per block state and places blocks with a 16-byte
record per visible quad. It was motivated by a spike that predicted 2,411 MB
of compact arena against 150 MB for state plus instances on `000001`. The
measured result is different in two ways that matter.

### Bytes: the state candidate is larger than the spike said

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

With textured models, 73% of `000001`'s states have quads off the 1/16
grid (fluid shapes, plants, rotated models) and cannot be instanced. The
state layout then falls back to the arena for most of the mesh and needs
11.2 GB; it is refused. The spike's 150 MB figure was a color-only result.

| Scene | Arena candidate | State candidate | Budget | Admission |
| --- | ---: | ---: | ---: | --- |
| `000002` color | 70.2 MB | 39.7 MB | 2,358 MB | arena |
| `2w...` color | 322.4 MB | 178.4 MB | 2,358 MB | arena |
| `000001` color | 2,482.6 MB | 2,308.5 MB | 2,358 MB | state (only fit) |
| `000001` textured | n/a | 11,173.7 MB | 2,358 MB | refused |

### GPU time: the state layout is 6-9x slower than the arena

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

### Admission rule

The arena wins whenever it fits the working set. The state layout is
chosen only when the arena does not fit, because it is the only way the
scene renders at all. `choose_layout` encodes this; it is not a byte
comparison. The budget check validates the layout that will actually be
uploaded, so a forced-arena session on `000001` is refused with the byte
count rather than silently uploading more than the budget.

## Greedy meshing, 2026-11-29

`--greedy-mesh` merges coplanar faces with identical material and lighting.
It predates this work and is off by default. Measured through the arena at
the same cameras (`--greedy` on the bench; structured output is off):

| Scene | Quads before | Quads after | Resident | Arena opaque p50 | With WBOIT |
| --- | ---: | ---: | ---: | ---: | ---: |
| `000002` color, 1080p | 2.30M | 1.91M (-17%) | 58.1 MB | 2.3 ms | not run |
| `2w...` color, 1080p | 10.66M | 5.51M (-48%) | 165.1 MB | 8.0 ms | 7.0 ms, 124 fps |
| `000001` color, 720p | 87.9M | 87.8M (-0.1%) | 2,506 MB, refused | n/a | n/a |

Greedy is the right tool for terrain and large flat surfaces and does
nothing for a material catalog where no two neighbouring blocks share a
state. It does not help `000001`.

### What this changes

- The compact arena stays the default interactive layout. It is faster
  than the state layout on every measured scene and its byte cost is 1.7x
  the state layout's, not 16x.
- The state layout is a fallback for scenes the arena cannot hold, and
  only for color-only or simple-geometry scenes where most states are
  eligible. For textured catalogs most states are ineligible and the
  layout cannot help.
- Greedy meshing halves terrain and should be the default for interactive
  sessions on flat or repetitive builds. It is a mesh-time option and
  composes with either resident layout.
- Two candidate follow-ups would narrow the state layout's GPU gap:
  precompute the AO byte offset into the instance record to remove the mask
  walk, and bind the state table as a storage-friendly layout (48-byte
  records) to replace raw word decoding. Neither has been tried; the 6-9x
  gap may not close.
- Instanced WBOIT should become the default interactive translucent path,
  not an opt-in baseline. The spec's "evaluate Sodium-style per-page sorting
  first" was based on the wall-clock comparison and should be revisited: WBOIT
  is order-independent, needs no per-frame CPU work, and already exists.
- A hollow textured build has not been measured. `000001` is 99.987% non-air
  by `inspect` and is treated here as a solid stress cube; the 60 fps claim
  for typical builds remains unverified until a hollow fixture is benchmarked.
- Dynamic uniform offsets are padded to the device alignment. A 16-byte
  stride passes every test with up to four regions and fails D3D12 validation
  on the fifth; the regression test uses eight regions.

## Compact WBOIT, 2026-11-29

`tasks/compact-wboit-spec.md`. The WBOIT baseline stored translucent quads
as 92-byte `GpuQuad` records in one global buffer with no culling. It now
encodes them as 32-byte `CompactQuad`s in per-region arenas through the
same `qualify` as the opaque layer and draws them through six compact WBOIT
pipelines with the same region and face-group culling as the opaque pass.
The `fs_wboit` weight and the composite are unchanged, so the image is the
same algorithm on a different packing.

| Scene | Translucent quads | Compact | Fallback | Bytes before (92 B) | Bytes after | Ratio |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `2w...` color | 100,622 | 96,479 (95.9%) | 4,143 (4.1%) | 8.8 MB | 3.3 MB | 2.66 |
| `000001` color | 8,876,533 | n/a (refused) | n/a | 778.8 MB | 270.9 MB if all compact | 2.88 |

`2w...` is a color-only scene whose translucent layer is water. 95.9% of
its water quads qualify: flat water at one level is an axis-aligned
rectangle on the 1/16 grid. The 4.1% on the fallback are the sloped quads
where the level changes between neighbouring cells, which the mesher emits
with float corners; they keep the 92-byte record and draw through the
full-record WBOIT pipeline. See "Water and the compact record" below.
`000001`'s split was not measured because its session is refused before
upload; the 270.9 MB figure is the all-compact lower bound.

### `2w...` color, 1920x1080, 60 frames, orbit

| Session | Frame p50 | Frame p95 | GPU frame p50 | GPU opaque p50 | GPU translucent p50 | Visible quads | Regions |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| sorted (auto)    | 81.14 ms | 123.51 ms | 53,755 us | 13,830 us | 35,194 us | 5,281,471 | 99/99 |
| compact WBOIT    | 14.74 ms | 16.27 ms | 13,537 us | 13,344 us | 184 us | 5,331,769 | 157/157 |

The spec's criterion was that compact records must not regress the fast
scene: translucent under 2x of the 92-byte baseline's 511 us, so under
1,022 us. **Measured 184 us, 0.36x of the baseline**, reproduced exactly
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

Compact translucent records did what the spec asked of them: the
translucent allocation drops from 778.8 MB to 270.9 MB. But `000001`'s
opaque geometry alone already exceeds this card's 2,358 MB working set
under both layouts (recorded above under "Block-state layout"), and no
221 MB of headroom exists for the translucent layer. The spec's "the
session fits the 2.35 GB budget" criterion assumed the state layout's
2,308 MB left room; it does not. `000001` color with WBOIT needs roughly
2.6 GB of resident geometry and remains an 8 GB-card case, as the opaque
layer already was. The translucent **pass** time on `000001` was
therefore not measured; the sorted path's 4.85 s translucent p50 on this
run (`auto gpu_us translucent_p50=4848765`) is the figure the compact path
is predicted to replace.

### Water and the compact record

A fluid surface is never on the 1/16 grid: a resting source sits at 8/9
of a block, and flowing water slopes between corner heights, so the mesher
emits `QuadPositions::Float` for it. `qualify` rejects those and they stay
on the fallback as 92-byte records. Flat water at one level across a cell
does qualify, which is why `2w...` keeps 95.9% compact; the sloped quads
where the level changes do not, and they are its 4.1% fallback. The
`stone_scene` parity test is the extreme case: all ten of its water
quads are fallback, and the WBOIT image is still byte-identical to the
sorted path. A unit test
(`fluid_surface_quads_do_not_qualify_but_full_cube_translucent_quads_do`)
pins the behaviour for water against ice and glass, which are translucent
full cubes and always qualify.

### `000001` on the 4 GB card: refused, and why

The spec's success criterion was "translucent pass under 500 ms on
`000001` color". That cannot be measured on this card, and not because of
translucency. Admission picks the state layout at 2,308.5 MB of a
2,358 MB working set (`state_smaller=true`); the opaque layer alone uses
98% of the budget. The compact translucent arena adds 270.9 MB
(8,876,533 x 32 B), so the WBOIT session needs 3,070,329,042 bytes and is
refused with that count. The translucent fallback split for `000001` was
not measured, because the session is refused before upload; the 270.9 MB
is the all-compact lower bound.

Compact packing removed the translucency blocker. The opaque layer is the
remaining one: the arena candidate is 2,507 MB and the state candidate
2,308 MB, both at or over a 2,358 MB budget before any translucent bytes
are added. That is the same conclusion the "Block-state layout" section
reached for the sorted path, and it is unchanged by this work.

For reference, on the same run the CPU-sorted `auto` session (the only
one that opens) reported `translucent_p50=4,848,765 us` of a
`frame p50=6,666,795 us` GPU frame: 73% of the frame in translucency,
consistent with the 79% the spec quotes. That is the figure the compact
WBOIT path is expected to replace once a card can hold the scene.

### What this changes

- Compact WBOIT is strictly better than the 92-byte baseline on every
  axis measured: 2.66x fewer translucent bytes on `2w...` with 4.1% on
  the fallback, 0.36x the translucent pass time, same image. The old
  `instance::encode_translucent_page` and `backend::draw_wboit_instances`
  are removed.
- `000001` does not become interactive on 4 GB. Its opaque layer is the
  blocker, not translucency; compact translucent records remove the
  translucency blocker without touching the opaque one.
- Byte parity with the CPU-sorted path holds on single-layer translucent
  scenes (the weight cancels in the composite). It is asserted in the
  tests rather than only the 15 percent tolerance.
## Culling, 2026-11-29

Layer 2 of `tasks/interactive-framerate-layers-spec.md`. Interactive
sessions now build a page graph at open and cull pages per frame on the
CPU before any region is submitted. The image at a given camera is
unchanged; the GPU tests compare the culled session against the flat
offline path byte for byte.

### How it works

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

### What the numbers say

- **The culling is correct but it does not buy frame time yet.** Every
  GPU frame above is byte-identical to the unculled path (checked on
  `000003` at six cameras and in the test suite), and the search
  rejects pages on every zoomed camera. But the compact arena draws
  whole regions, and a region is skipped only when all 16 x 4 x 16 of
  its pages are hidden, which needs a solid mass at least 528 x 192 x
  528 blocks. Neither fixture has one. The GPU time changes in the
  table come from the region frustum test that already existed
  (24 to 22 and 16 to 12 regions). Page culling pays off when pages
  are the draw unit, which is layer 3.
- **Solid stress cubes have little to hide.** On `000003` the search
  rejects 12,152 of 16,384 graph pages at yaw 0, but those pages have
  no mesh geometry: the mesher already removed every enclosed face.
  Only 15 to 112 drawable pages are hidden, under 3%. The culling is
  worth its CPU cost on hollow builds, sealed rooms, and interiors,
  which the private fixtures do not include.
- **`000002` is not a solid cube at the page level.** Five of its 1,024
  materials (`blue_ice`, `dried_kelp_block`, `muddy_mangrove_roots`)
  are not opaque full cubes, and they are scattered through 13,173 of
  its 13,824 pages, a median of 20 such blocks per page. Each opens the
  faces it touches, so the search travels through nearly every page and
  only 33 are hidden. That is the right answer for that scene.
- **Zoom makes `000002` fill-bound.** At zoom 4 each quad covers 16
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

### What the measurements changed

- **The slot cap had to come from data.** `SLOT_QUADS` started at
  3 * 16^3 = 12,288, the most quads a page of full cubes can expose. On
  `000001` the per-page drawable count is **p50 34,437, max 35,568** (a
  material catalog has stairs, fences, and plants that emit many quads per
  block), so every page overflowed and none used the arena. The cap is
  now 9 * 16^3 = 36,864, 1,179,648 B per slot.
- **Admission is per quad, not per page.** The first version sent a page
  to a private fallback buffer if any quad failed to qualify. Nearly every
  page of a catalog has an off-grid model quad, so that rule produced zero
  compact draws and 172 binds per frame. Qualifying quads now take the
  arena slot and the rest go to one shared fallback buffer, exactly as the
  offline arena splits a region. The frame records two binds.
- **A full budget must stop the loader.** Checking the budget after
  encoding made the loader mesh and encode every still-missing page every
  frame and discard it: 1,350 page builds per frame, 12 s of CPU, for a
  steady image. Pages are ranked, so the loop now stops at the first page
  that does not fit.
- **Fixed-size slots waste budget on sparse pages.** Each resident page is
  charged one slot regardless of fill. With 512 MB and 1.125 MB slots the
  arena holds 455 pages; the 4x camera on `000001` wants 1,524, so
  1,372 stay missing and the image is the nearest 455. This is the spec's
  open question (fixed worst case versus a free list of variable slots)
  and the numbers say variable sizing is the next lever: color-only
  `000001` keeps 240k fallback records against 7.84M compact quads, so
  the compact records are what the budget should track.
- **Textured catalogs lean on the fallback.** With the 26.2 jar, 3.88M of
  `000001`'s resident records are full 92-byte fallback records (357 MB of
  the 536 MB budget), because 73% of its states have quads off the 1/16
  grid. That is why textured holds 152 pages where color-only holds 436.
  The compact record cannot help those quads; the residency budget does.

### Budget scaling on the merged tree, 2026-11-29

Measured after all three layers were merged, on an otherwise idle machine,
`000001` textured, 720p, 4x zoom:

| Budget | Pages resident | Visible quads | Frame p50 | p95 | Binds |
| --- | ---: | ---: | ---: | ---: | ---: |
| 512 MB | 152 of 1,524 | 3.53M | 25.3 ms | 29.5 ms | 2 |
| 1024 MB | 304 of 1,524 | 7.06M | 56.8 ms | 62.3 ms | 2 |
| 2048 MB | out of memory | n/a | n/a | n/a | n/a |

Frame time scales with visible quads (1.5x the pages, 2x the quads, 2.2x
the time), so the per-page cost the arena removed is gone and what remains
is pure geometry. The 4 GB card's 2.35 GB working set cannot hold the
whole 4x frustum of textured `000001` at fixed 1.125 MB slots; 1024 MB is
the largest budget that fits, and it draws 20% of the wanted pages.

The fallback buffer is now allocated with `create_buffer` plus
`write_buffer` rather than `mapped_at_creation`: wgpu stages a mapped
buffer through a size-capped copy that fails well below `max_buffer_size`
on a 357 MB fallback. The loader also bounds the fallback's combined bytes
by the device's single-buffer limit and refuses a page rather than failing
at upload.

### Occlusion-guided page requests, 2026-11-29

Spec: `tasks/residency-occlusion-requests-spec.md`. The residency session
now builds the layer 2 `PageGraph` at open and runs the same occlusion
search the frame session runs before it ranks pages. A page the search
rejects is never meshed, uploaded, or charged against the budget. The
statistics carry `pagesTotal`, `pagesFrustum`, `pagesOccluded`, and
`pagesDrawn`; `missingPages` keeps its wanted-but-not-resident meaning so
the bench's stall detection still converges. The image is byte-identical
to the flat session on `sealed_cavity_scene` at 4x zoom, where the 27
interior pages are no longer requested.

Whether this helps a scene is decided by one number: how many pages are
opaque full cubes on all six faces. The bench reports it as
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
culling section recorded for `000002`, at its extreme. Page-level
occlusion cannot help `000001`, and no implementation of it will: the
wall count is a property of the scene, not of the search.

Frame time on `000001` is unchanged within noise (p50 25.1 ms before,
26.3-27.0 ms after; the session does the same work). The graph build is
one pass over the blocks and is inside `loadMs` (2.39 s before, 2.14-2.17
s after, both dominated by meshing the first 152 pages).

### What this changes

- The residency path and the frame session share one cull
  (`cull::page_cull`); the root selection moved out of `frame.rs` so the
  two cannot drift.
- The viewport predicate must be geometric and keyed by page index. The
  first wiring passed mesh page origins (block coordinates) to a graph
  keyed by page index, so every page was unknown and nothing was
  occluded; the second passed page index to a predicate that expected
  block origin, so the frustum was wrong. Both are pinned by the GPU
  tests on `sealed_cavity_scene`.
- `wallPages` is the first thing to read on a new scene. A hollow build
  with stone or plank walls will sit near `000003`; a catalog or a
  glass-heavy build will sit near `000001`.
- On `000001` the next lever is not culling. It is variable slot sizing
  (455 of 1,524 wanted pages fit at a fixed 1.125 MB) and a wider compact
  record (73% of its textured states fall back to 92 bytes).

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

#### Why the headroom is 40 percent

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

The headroom can drop back toward 25 percent once the fallback uploads
incrementally instead of being rebuilt. That is the next slice. Until
then this is a single-host measurement; the constant is named so a second
card can turn it into a range.

#### What this changes

- The arena is no longer a pre-allocation. The 1024 MB budget went from a
  1024 MB arena to 360 MB, and its frame time from 63 ms to 42 ms with
  the same 304 pages resident; the gain is consistent with less memory
  pressure on the card, not with any draw-path change.
- A 2048 MB budget opens on the 4 GB card and loads 416 pages, 2.7x the
  512 MB budget, because the cap is 1,403 MB rather than a refusal.
- `effectiveBudgetBytes` in the bench output is the number to compare
  against `requestedBudgetBytes`; when they differ the card, not the
  caller, set the budget.
- `rebuild_fallback` is now the largest avoidable cost on the load path:
  it is the load-time peak above, and it is also why `loadMs` grows
  faster than the page count (304 pages take 6.4 s, 416 take 8.1 s,
  while 152 take 2.3 s). Incremental fallback upload is the next lever.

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

#### Why compact and fallback use different allocators

The spec first had both arenas on size classes. On `000001` that halved
the resident pages: its fallback pages are 2.4 MB, which lands between the
2 and 4 MiB classes and wastes 40 percent, and the contiguous buffer it
replaced had no waste at all. Fallback record counts do not cluster, so
classes are the wrong tool there; first-fit over byte ranges is the right
one, and a scene of equal pages, which is every stress fixture, never
fragments it. Compact records do cluster (`000003` at 256 quads, `000001`
at about 21,000), so classes fit them, and `000003` is the proof: 1,952
pages at 8 KB each in 16 MB.

#### What the measurements say

- **Small-page builds are the big win.** `000003` holds every wanted page
  in 512 MB at 16 MB charged. Under fixed slots it held 23 percent of them
  at 536 MB.
- **`000001` does not gain, and loses a little at 512 MB.** Its compact
  class rounds 0.7 MB up to 1 MiB (30 percent waste) and its fallback
  first-fit leaves holes: at 512 MB the largest free fallback range is
  1.7 MB against a 2.4 MB page, so the arena grows 21 times and still
  holds fewer pages than the fixed slot did. At 1024 and 2048 MB it is
  within noise of the fixed-slot row on pages and ahead on load time
  (6.4 s to 4.0 s), because `rebuild_fallback` is gone.
- **The headroom stays at 40 percent, and the reason changed.** It was
  raised for the fallback duplicate; with that duplicate removed, 32 and
  25 percent both still fail on `000001` at 2048 MB. What the headroom
  covers is the gap between arena capacity and charged bytes: compact
  class rounding, fallback first-fit holes, and increments minted whole.
  At a 1,316 MB charge the arenas hold about 1.4 GB and the atlas another
  256 MB. The constant can drop when capacity tracks charge more closely.
- **The opening layout matters more than growth.** The first design
  minted one allocation of every class on open. Any scene past a single
  page then grew once per page, and a budget smaller than the opening
  arenas could not grow at all. Every class now gets an equal share of the
  first increment (868 of 8 KB, 3 of 2 MiB), and a scene of any one page
  size holds dozens of pages before the first growth.

#### What this leaves

- `000001`'s compact class waste: 0.7 MB rounds to 1 MiB. A 768 KB class
  would halve it; the class table is powers of two for alignment, so this
  needs either a non-power-of-two class or a finer grid below 1 MiB.
- `000001`'s fallback holes: first-fit grows 21 times at 512 MB because
  evicted 2.4 MB ranges do not always rejoin into something a 2.4 MB page
  fits. A larger fallback increment, or coalescing on growth, would
  reduce the growths; the page count would not change much because the
  holes are already counted against the budget.
- `slot_bytes()` and `slot_quads()` remain on `PageResidencySession` as
  aliases for `MAX_CLASS_BYTES`; every caller now means the largest class
  by them. Removal is a follow-up.

### Host cache, 2026-12-02

Spec: `tasks/residency-host-cache-spec.md`. A page evicted from the
arenas keeps its encoded records in a bounded LRU cache in host memory;
when the camera comes back the page is uploaded from the cache instead of
meshed. The budget is ten percent of host RAM, clamped to 64 MiB..8 GiB;
the render crate does not probe RAM, the caller passes the budget through
`with_host_cache_bytes`. The cache is keyed by page origin alone, which
is valid because records depend only on the lighting profile and the frame
origin, both fixed at `new`; `draw_frame` now refuses a lighting change.

| Scene, 720p, 4x | Cache | First load | Revisit | Revisit hits / misses |
| --- | --- | ---: | ---: | ---: |
| `000003` textured, 512 MB | on, 4.9 GB budget | 806 ms | **289 ms** | 1,919 / 0 |
| `000003` textured, 512 MB | off | 784 ms | 776 ms | 0 / 1,919 |
| `000001` textured, 1024 MB | on | 3,904 ms | 155 ms | 94 / 136 |

Revisit is measured by the bench: it zooms 8x further so pages leave,
then returns to the original camera and loads until nothing is missing.
The frame's `loadMs` and `revisitMs` are wall time including the GPU wait.

#### What the numbers say

- **`000003` is the clean case.** Every one of the 1,952 pages leaves on
  the zoom and every one comes back from the cache; the revisit is 0.36x
  the first load, and the gap is mesh time. With the cache off the
  revisit equals the first load within noise, so the ratio is the cache
  and nothing else.
- **`000001` revisits faster but not completely.** The 32x zoom loads new
  pages, which evict the original ones before all of them are cached;
  on the return 94 come from the cache and 136 are meshed. The budget
  is not the limit (the cache holds 4.9 GB); the resident set is, and a
  camera that jumps far enough will always re-mesh some of what it left.
- **The host cost is visible and bounded.** `hostCacheBytes` in the bench
  is the cache's charge; resident pages hold their own `Arc` on top, so
  the host carries at most the VRAM budget plus the cache budget. On
  `000003` that is 16 MB plus 16 MB.
- **Lighting is pinned.** Records carry AO bytes from the profile in
  effect at load; a frame under another profile is refused rather than
  served the wrong bytes. No caller changes lighting mid-session today.

### `000001`: what the images show, 2026-12-03

Rendered through the residency session at 720p, 4x zoom, with textures.

| Budget | Resident / wanted | Load | Frame p50 | Edge |
| --- | ---: | ---: | ---: | --- |
| 512 MB | 135 / 1,524 (9%) | 1.8 s | 25 ms | pages missing at the corners |
| 1024 MB | 300 / 1,524 (20%) | 4.3 s | 39 ms | fewer gaps |
| 2048 MB (cap 1,403) | 406 / 1,524 (27%) | 6.7 s | 59 ms | none visible at this camera |

Every pixel that is drawn is correct: no missing textures, no wrong
colours, no flicker. The scene is a dense random mix of 23,815 block
states, so the "noise" is the scene. What the budget changes is how much
of it is there, not whether it is right. At 512 MB the corners are
jagged because `desired_pages` ranks by distance to the camera target
and the budget runs out before the far pages. The frame rate is fine
(40 fps at 512 MB); what a user would call "stutter" is pages appearing
in batches of 32 as the camera moves, not a slow frame.

`000003` for contrast, same card, zoom 1: 4,232 of 4,232 pages resident,
15 ms per frame, 0.8 s load, every edge in place. That is the class of
scene the residency path was built for, and it is complete.

#### Why FSR-style upscaling does not address `000001`

The idea was: render at low resolution and upscale, as FSR does. It does
not fit, because `000001` is vertex-bound, not fill-bound.

| Zoom | Quads per screen pixel |
| --- | ---: |
| 4x | 6.6 |
| 1x (auto-fit) | 38 |
| whole scene, 130M quads on ~260k cube pixels | 500 |

Each page holds about 49,000 quads (23,000 compact, 26,000 fallback) and
projects to about 7,400 pixels at 4x. The vertex shader transforms all
of them every frame; the fragment shader runs once per pixel. Rendering
at half resolution halves the fragment work and leaves the vertex work
untouched, so the frame time barely moves. FSR is the right tool when
the fragment stage dominates, which is `000003` at 4K, not here.

#### What the quads-per-pixel number does suggest

A quad that covers 0.08 pixels does not need to be drawn as geometry.
Downsampling the 4x render to 8 pixels per page and scaling it back up
with nearest neighbour produces an image that is, for this scene,
indistinguishable from the full render: a uniform random mix has no
structure to lose at that scale. That is not true of a build, where 8
pixels per page erases doors and window frames, so any method built on
this has to be distance-driven, not global.

The method this points to is a page impostor: bake a page's geometry
once into a small texture per view direction and draw one quad instead
of 49,000. Under the orthographic camera an impostor depends only on the
view direction, not on position, which is a large simplification over
the perspective case. The cost is the number of direction slices: at 4
pixels per block a 5 degree turn moves a block 8 deep by about 2.8
pixels, so slices every few degrees, or a relaxation that accepts
blur between them. Feasibility spec: `tasks/page-impostor-feasibility.md`.

### `四边形大宗`: a real redstone machine, 2026-12-03

A 53 x 40 x 31 redstone machine (v7, data 3953, 12,322 block entities,
37 percent air). The first private fixture that is a built structure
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

**Occlusion is inert here, and that is correct.** `wallPages` is 0 of
24. The machine is an open frame of redstone dust, glass, repeaters,
and stairs; a face closes only when all 256 blocks along it are opaque
full cubes, and no face of this build is. A finer graph does not change
that: an opt-in diagnostic (`cull::tests::finer_cells_close_faces_on_a_real_build`,
`BLOCKSCOPE_CULL_SCENE=<file>`) counts closed cells at 16, 8, 4, and 2
blocks: 0 percent, 0, 0, and 7. The scene has almost no opaque surface
to hide anything behind, so there is nothing for any page-level search
to find. This retires "make the occlusion graph finer" as a direction
for real builds; the graph is already as good as the geometry allows.

**Not a fixture for the impostor spike.** It renders in a millisecond,
so an impostor has nothing to solve, and its structure is repeating
horizontal layers that would survive a coarse bake without showing the
loss. The spike still needs a hollow build with doors and windows.

### Residency transparency and incomplete previews, 2026-12-05

The residency encoder previously skipped every translucent quad. It now
encodes compact and fallback translucent records separately, uploads them
under the same budget as opaque records, draws against opaque depth using
the existing WBOIT pipelines, and composites once. Opaque-only scenes do
not allocate translucent arenas or composite. Admission covers both layers
atomically; eviction and the host cache retain both layers. An adapter
without WBOIT refuses a translucent page explicitly.

The local `blockscope-view` window had a second defect: it loaded at most
32 pages per frame but requested no next redraw after presenting. A still
window could remain partly loaded until another input event. It now
requests another frame while loading progresses, stops when ready or
resource-limited, and labels the title `loading`, `ready`, or `budget limited`.
Its `--png` waits for loading to settle; `--frames N` caps a smoke run and
exits when loading settles, using the same redraw scheduling as normal use.

From the local window directory, using the 26.2 client jar:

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
On `四边形大宗`, alpha coverage comparison found **0 CPU-only pixels** and
**2 GPU-only pixels** at (849, 173) and (851, 174); 41,455 of 921,600 pixels
had any RGBA difference. The real scene therefore restores all CPU-visible
coverage but does not meet the spec's strict zero-extra-pixel criterion.
The two extra opaque edge pixels and the full performance matrix remain
follow-ups, not a claim of exact CPU image parity.

Validation: workspace library/binary/integration tests with the GPU feature,
all 53 existing GPU tests, four new residency GPU regressions, CPU goldens,
and four local-window unit tests pass. Strict workspace all-target clippy
passes with `blockscope-cli/gpu,blockscope-cli/diagnostics`. The unmodified
`cargo xtask check` stops because `examples/cost_attribution.rs` references
diagnostic-only render exports without requiring the diagnostic feature;
this is outside the residency fix. The workspace suite with
`blockscope-cli/gpu,blockscope-cli/diagnostics` also passes: 1,180 tests,
0 failures, 13 existing ignored tests, including the expensive private
`000001` attribution baseline with its original assertions.

### The Forbidden City world: 477 million blocks, 2026-12-03

`test-No2/故宫.litematic` (40 MB, 122 regions, 5120 x 256 x 6656,
476,584,022 non-air blocks, 12,090 block entities, 1 diagnostic). Not a
building but a world with terrain; fifty times `000001` by block count
and 265 times by 16^3 pages (729,088 against 2,744). Nothing in the
residency path has seen a scene this size.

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
Page-level occlusion has something to find here. The step from 16 to 8
is where a finer graph would pay (3 to 10 percent, 29 times the absolute
count); 8 to 4 and 4 to 2 add little. If the graph is ever made finer,
8 is the cell, and this is the scene to measure it on. That is a
follow-up, not part of this slice; the production graph stays at 16.

Whether the residency path can hold a camera on this world at all is
being measured; the row goes here when the bench returns.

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

Two findings, one of each kind.

**Occlusion works on a real world.** The search rejects 8,661 pages
before they are ever requested. On `四边形大宗` it rejected none because
that build has no walls; here it has 20,473 walls to work with and it
uses them. The graph built in 785 s in the diagnostic above is the same
one the session builds at `new`, and it is doing what layer 2 promised.

**The load is bound by page selection, not by meshing or the card.**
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
The fix is a slice of its own: cache the selection per camera and
recompute only when the camera moves. Spec:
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

`loadMs` for the six frames: 17,535 ms before, 2,976 ms after. The
first frame recomputes, as it must; every later frame on the still
camera is served from the cache, and the selection side of the frame
goes from 2.8 seconds to tens of microseconds. The spec's criterion was
under 1 ms; the stale scan it expected to cost 0.2 ms at 3,840 resident
pages costs almost nothing at 192, which is what six frames hold.

Two things made the cached path this fast, and the review caught the
first. Caching the ordered vector alone would have left
`prepare_pages` rebuilding the membership set from it every frame: a
244,721-key sort that would have put the floor near 10 ms. The set is
cached with the vector and the cull, as three `Arc`s. The missing count
is one invariant on every frame, wanted minus resident-and-wanted minus
loaded, which replaced a scan of the whole wanted list after the load
loop.

The small scenes do not regress: `000003` at 512 MB loads in 688 ms
against 836 before, `000001` in 1,843 against 1,644, both within noise
and both with `selectionRecomputes` 1.

What remains on a converged still frame of this world is the load
loop's scan over `desired`: 244,721 `contains_key` lookups, estimated
at 5 to 12 ms, outside the `select_us` window. The bench's steady-state
pass does not reach a converged frame at 512 MB (the budget holds 192
of 244,721 pages), so this is not yet measured; it is the follow-up if
a still frame on a world this size shows any cost above 1 ms.

### Two shader defects found through the debug window, 2026-12-04

The window showed textured scenes wrong. The first report was a blue
tint, which was the window's own bug: softbuffer wants one `u32` per
pixel holding `0x00RRGGBB` as a number, and the blit packed the RGBA
bytes in order, putting red in the low byte. Fixed in the window, not
here.

Behind it were two real defects in the compact record's shaders, both
invisible until a textured cutout quad is drawn. No test did that: the
textured parity test runs the offline instance path, and the cutout
parity test is untextured with alpha 255.

**UV corners.** `corner_uvs` in `compact.rs` orders the UV corners by
index: 0 is (u0, v0), 1 is (u0, v0+dv), 2 is (u0+du, v0+dv), 3 is
(u0+du, v0). Both shaders instead picked the UV step from the position
sign table, which says which tangent extreme a corner sits at. The two
orders agree only on -Z, so the other five face groups drew a rotated
texture. Measured on a lone block with an opaque asymmetric texture at
yaw 0, elevation 30: max channel delta 140 over 1,886 pixels before,
zero after.

**Cutout flag.** The record packs it in bit 3, which is inside the
face-group code (`PACK_NORMAL` is bits 0..=2), and both shaders masked
bit 0. So the alpha test never ran on -X/-Y/-Z: a leaf's transparent
texels wrote depth and hid whatever was behind them. On +X/+Y/+Z it ran
on every quad. A render test cannot see this when nothing is behind the
quad, because a fragment written with alpha 0 looks the same as a
discarded one; the guard is a unit test that compares the shaders' flag
constants with the record packing.

`compact.wgsl` and `instanced.wgsl` both had both defects, so both
interactive GPU paths were affected. The offline GPU path and the CPU
path were not: they use `instance.wgsl`, which carries all four UVs per
vertex and reads the layer from the low two bits of `flags`.

What this means for the earlier claim that "every pixel that is drawn
is correct": it held for untextured scenes and for the offline paths.
On the interactive compact path, textured faces were rotated and
cutout holes were opaque. Both are fixed and pinned by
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
pages and the zoom return uploads zero. The Forbidden City startup now reuses
the mesher's occupied-page index and samples boundary faces for the occlusion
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

The local window now builds encoded opaque, cutout and translucent page
records once in host memory. The GPU keeps pages within its geometry budget.
Each camera frame draws resident geometry directly and uploads visible ranges
from the remaining host pages through a reusable vertex buffer. Opaque depth
from both sources is complete before translucent accumulation and compositing.
During initial preparation the window accepts camera moves and can draw the
pages built so far. Once prepared, a camera change requires zero mesh builds.

For frames with at least 128 MiB of opaque records outside the cache, the
renderer draws depth bands front to back. An 8-pixel tile stores the farthest
depth of **every** pixel. The current-frame depth may reject an entire page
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

The current native-window comparison is recorded in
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

