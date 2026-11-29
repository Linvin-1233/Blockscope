# Interactive Pipeline Performance

This page records the interactive GPU path: the compact region arena drawn by
`GpuFrameSession::new_interactive`, measured with per-pass timestamp queries.
It is separate from [performance.md](performance.md) because the measurement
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

