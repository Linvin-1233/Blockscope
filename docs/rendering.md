---
title: "Rendering and PNG Output"
description: "CPU, experimental DDA, and GPU rendering, camera controls, streaming, performance measurements, and determinism."
---

Phase 3 renders the Phase 2 mesh to an RGBA PNG. The default path uses an orthographic camera and a tile rasterizer on the CPU; an optional offscreen GPU backend shares the same scene and mesh pipeline. No Minecraft client is required.

Textures are optional: without a resource pack the renderer uses flat block colors; with one it samples the pack textures. See [Resource-Pack Materials](/textures).

## Pipeline

```text
Scene + Mesh
  -> Camera (orthographic fit, internal supersampled size)
  -> triangle build (page origin, lighting, AO, UV)
  -> backend
       CPU: tile rasterizer (depth, culling, alpha, texture sampling)
       GPU: wgpu render pass (depth, alpha, atlas texture sampling)
  -> RGBA8 buffer (supersampled)
  -> box-filter downsample
  -> PNG
```

## Experimental CPU DDA

`blockscope render scene.litematic --backend dda --output scene.png` selects a
single-view CPU renderer explicitly. It shares the original camera, block
surface rules, material snapshots, quantization, downsampler and row writer.
The CLI prepares entity, item and sign geometry before creating the destination.
The library's block-only constructor still rejects retained records. See the
[CLI guide](/user/cli) for asset requirements and geometry reporting.

The sparse index stores local palettes for 16³ sections and a 64-bit mask
of occupied 4³ subcells. Later regions can overwrite earlier ones with air.
Geometry protruding outside its source cell is also indexed at candidate
destinations. Only the traversal bounds expand. Framing uses the scene bounds.
Ray intervals include negative camera depths. When a ray lies on a grid plane
or crosses an edge, it tests adjacent owners before advancing. When slab
intersections round a tangent in opposite directions, the walker rechecks
the entry point against the closed bounds using the same coordinate-scaled
tolerance as cell traversal. A grazing interval gets a single boundary visit.
When the origin lies on a grid plane within that tolerance and the normalized
direction has only roundoff along its normal, clipping and stepping both treat
the ray as parallel to the plane. A ray starting away from the plane retains
its slope so that it can still enter a distant section.

The overhang builder frees the per-section span buffer before reserving
additional sections. A separate allocation test measures the construction
peak, then checks the exact byte limit and a one-byte shortfall.

The CPU rasterizer orders translucent triangles by average depth. DDA orders
actual intersections at each internal sample. A shared quad diagonal is
counted once. Folded faces can have two distinct intersections. Passing
cutout samples terminate the ray at alpha ≥ 0.5. Transparent hits strictly
in front of that sample are accumulated front to back. The remaining
transmittance is applied to the terminating surface or the background.

For depth testing against an axis-aligned plane, both paths intersect the
camera ray with the constant world coordinate. Coplanar translucent fragments
cannot leak through an opaque surface just because the two triangles have
different interpolation errors. A genuinely closer layer still blends. The
CPU keeps its original f64 transparency sort keys. In exact mode, translucent
quads whose vertices round-trip relative to the rounded camera center store
those local positions. Binning, spill and tile replay project them in f64 so
a rounded screen edge cannot move onto a sample center. Other quads and fast
mode retain compact projected points. The triangle and spill sizes are unchanged.
Sloped faces retain their interpolated depths. Exact CPU and DDA colors can
still differ at projected edges or where translucent layers exchange depth.

The side-on 3 × 2 × 1 stone regression at 65 × 64 now retains all 32 boundary
pixels and leaves the adjacent background clear. In the synthetic textured
golden, 76 pixels change where the chest lid and body coincide. The two faces
now resolve consistently in submission order. No other golden changed.

The same DDA build must produce identical PNG bytes across thread counts
and band heights. The comparison tests (`crates/render/src/dda/tests/parity.rs`)
separately check an independent world-space solver and replay the CPU's
ordering, diagonal coverage and f32 projection. DDA stays outside automatic
selection and the shared service protocol.

## GPU Backend

GPU rendering is a runtime-selected feature. Windows, macOS, and Linux GNU
release artifacts compile it; source builds enable it with `--features gpu`.
Linux musl and wasm stay CPU-only.

```bash
cargo build --release -p blockscope-cli --features gpu
cargo run --release -p blockscope-cli --features gpu -- render model.litematic --backend auto
```

The default backend is `auto`, which runs a deterministic policy and reports
the backend that produced the image through `backendUsed`. `--backend cpu` is
the byte-exact reference and the explicit exactness override; `--backend gpu`
still forces the GPU and fails with `BACKEND_UNAVAILABLE` when no hardware
adapter exists. Projected end portal and gateway materials need no special
case in a build with the `gpu` feature: the GPU renders them natively at
static phase zero, under the ordinary adapter and budget admission, so their
presence alone does not force a CPU fallback. A build without that feature
still falls back to the CPU for a render that actually submits such a
material; `--backend cpu` remains the byte-exact reference. The gateway beam
effect is not included. The service protocol accepts the same `backend` value (`cpu`,
`gpu`, or `auto`; default `auto`) and advertises `backends` in its `hello`
message.

`auto` chooses the GPU only when the estimated render is faster: at least
10,000 quads, a hardware adapter, a safe f32 scene span, an allocation inside
the 60 percent VRAM working set, and a predicted 5 percent win over the CPU
cost model. When the GPU context is uninitialized and the CPU has eight or more
threads, `auto` prefers the exact CPU for single-view one-shot jobs because
shader compilation and device setup cannot be amortized; multi-view jobs and
weak CPUs can still choose the GPU. The model uses the resolved thread count,
internal pixel count, view count, and streaming mode; the measured R1/R2
results are in
[Performance Baselines](/performance#gpu-performance-path-final-results-2026-11-06).
When detection is uncertain the policy prefers the CPU.

The backend is offscreen: it creates an instance, a high-performance adapter,
a device, a color target, and a depth target, then reads the RGBA pixels back.
It rejects software adapters (`DeviceType::Cpu`), so explicit `gpu` fails with
`BACKEND_UNAVAILABLE` instead of silently using a slow fallback. The device,
pipelines, and texture atlas are cached for the process lifetime; the first GPU
render pays adapter and shader-compilation setup, later renders do not.

For frame sequences, `GpuFrameSession` uploads the opaque/cutout instance table
once and keeps it resident. Each `render_frame` call rewrites only the camera
uniform and re-projects the translucent layer, so a video loop does not rebuild
or re-upload the solid mesh. Resident geometry is bounded by the 60 percent VRAM
working set; large scenes still use the streaming `GpuRenderSession`.

Video encoding runs in an external ffmpeg process. MP4 frames are streamed over
a pipe; GIF frames are written to a bounded temporary raw file and encoded with
two palette passes. `--encoder auto` probes NVENC, Quick Sync, AMF,
VideoToolbox, or VAAPI at the requested output size on first use and falls back
to libx264. An explicit hardware encoder never falls back silently. Hardware
encoding is independent of the rasterization backend, so `--backend gpu` and a
software encoder (or the reverse) are both valid.

Implementation notes:

- Opaque and cutout geometry uploads one 92-byte `GpuQuad` per quad and uses a
  6-vertex instanced draw. The vertex shader performs the camera-relative
  transform, UV decode, AO, and quad expansion. Backface culling remains a CPU
  dot product for a single view and runs in the shader for shared multi-view
  uploads.
- Translucent triangles are quantized into 128 camera-depth buckets, spilled to
  temporary files above the 262,144-record cap, and drawn far-to-near into
  `Rgba16Float` accumulation and revealage targets. A full-screen composite
  resolves Weighted Blended OIT over the opaque target. Within a bucket the
  result is order-independent; across intersecting translucent surfaces it is
  visually approximate, not the CPU's per-tile order.
- Textures are shelf-packed into one RGBA8 atlas. Nearest and bilinear sampling
  are implemented in WGSL with the CPU's wrap and half-texel rules, which keeps
  atlas neighbors from bleeding. The atlas and bind groups are cached per
  material snapshot; the cache is one quarter of the VRAM working set, clamped
  to 64-512 MiB.
- The color target stores premultiplied alpha. Source-over blending matches the
  CPU accumulator, and the resolve pass box-filters supersamples before
  dividing by alpha, the same order as the CPU downsampler.
- Solid backgrounds are cleared premultiplied; transparent backgrounds clear to
  zero.
- GPU rendering supports page streaming with `--backend gpu` and
  `--stream-mesh=auto|on`: chunks feed `GpuRenderSession` and are dropped after
  their draw. `auto` estimates the quad count from a deterministic page sample
  before choosing the backend. Multi-view GPU jobs retain the full mesh so one
  upload feeds every view; GPU streaming is single-view in v1.
- GPU allocations are admitted inside 60 percent of adapter VRAM. The platform
  probe reads sysfs on Linux; other platforms use a conservative 2 GiB
  (discrete) or 1 GiB (integrated/virtual) floor. `BLOCKSCOPE_GPU_VRAM_BYTES`
  overrides it. Instance uploads are split into 32 MiB batches so the
  three-slot staging ring stays bounded.
- The GPU vertex shader uses camera-relative f32 coordinates. Scenes whose
  largest bounding-box span exceeds 16,777,216 blocks fall back to the CPU
  (`auto`) or return `BACKEND_UNAVAILABLE` (explicit `gpu`). The precision test
  keeps the projection error below 0.05 pixels at that limit.

Parity with the CPU reference is visual, not byte-exact. On the R1 D3D12 host,
the 96x96 parity scenes keep a maximum channel delta of 1 with exact alpha
coverage, but the differing-pixel counts are 11.3 percent for the translucent
hybrid, 9.1 percent for opaque/cutout, and 2.7 percent for textured opaque. The
spec's 0.1 percent differing-pixel target is recorded as not met; the maximum
delta target is met. GPU output therefore does not participate in the byte-exact
golden PNG suite; the CPU backend remains the reference for goldens and for
callers that require exact output.

## Camera

- Orthographic projection.
- Default preset: `isometric_preview_v1`, yaw 45°, elevation 30°.
- Yaw follows the reference Litematic viewer: yaw 0 looks from +Z (south), yaw 45 looks from the south-west, and yaw 225 looks from the north-east. The default view therefore shows the south and west faces of the structure.
- The camera looks at the center of the scene bounds.
- The scene is fitted with padding; default padding is 16 px.
- `--sphere-fit` switches the fit from the yaw-dependent projected silhouette to
  the rotation-invariant bounding sphere. Use it for turntables or animated
  camera orbits so the framing does not pulse as yaw changes.
- World positions are `MeshPage.origin + page-local vertex`.
- Screen Y is flipped so image coordinates follow PNG top-left origin.
- Smaller camera depth means closer to the camera.

The camera basis:

```text
forward = normalize([cos(elev)*sin(yaw), -sin(elev), -cos(elev)*cos(yaw)])
right   = normalize(cross(forward, world_up))
up      = cross(right, forward)
```

## Mesh Inputs

The mesh builder splits the scene into 16x16x16 pages and can build pages in parallel (`--threads`, `0` uses all cores). Pages are merged in origin order, so output is byte-identical to a single-threaded build. Both the asset-backed and color-block paths resolve states into an immutable snapshot before workers start, because the mutable catalogs are not `Sync`.

The rasterizer consumes the Phase 2 mesh:

- page-local positions,
- face normals,
- straight RGBA block colors or texture tint,
- texture id and per-vertex UVs,
- render layer and shade flag,
- per-vertex ambient occlusion.

### Fluid and redstone surfaces

Water and lava use a surface built from the neighboring fluid columns rather than the cached per-state box. The mesher computes four top corner heights with vanilla's weighted averaging, hides faces shared with the same fluid, and promotes a column to a full block when the same fluid sits above it. A flowing channel therefore becomes one continuous slope, and internal translucent faces no longer introduce seams. The resting heights are `8/9` for source and falling levels and `(8-level)/9` for levels 1-7.

Waterlogged blocks keep their own model and add the same shaped water layer. This covers stairs, slabs, walls, leaves, signs, coral, and the always-water kelp/seagrass blocks; waterlogged full opaque blocks skip the layer because it would be hidden. Bubble columns use the fluid surface directly.

Redstone wire resolves to a flat dust plane. Textured renders tint it through the pack model's `tintindex`; the built-in color catalog uses the same `power=0..15` gradient, so redstone remains readable without a resource pack. The gradient spreads the low-power steps apart so power 0 and 1 are visibly different.

### Greedy merging

`--greedy-mesh` runs a conservative merge pass after face culling. It only combines axis-aligned unit faces that share the same normal direction, plane, texture, color, render layer, shade flag, uniform ambient-occlusion value, and UV mapping. Translucent faces are never merged because their draw order matters.

Textured merges are capped at seven blocks per axis so Q12 UVs stay inside `i16`; untextured faces can merge across a whole 16-block page. Plane merging is page-local, so a flat surface is split at 16-block boundaries.

The pass is opt-in: random-palette stress scenes see less than 1% fewer quads and pay extra mesh time, while large flat or repetitive builds can drop quads by about 28x on a full textured 16x16 page (up to 49x for a 7x7 rectangle) and up to 256x for untextured pages. Merged quads may change a small number of edge pixels because rasterization and UV rounding differ from the original per-block quads.

Backface culling uses the camera forward vector:

```text
dot(quad_normal, camera_forward) >= 0 -> cull
```

Cross-plant quads are emitted as double-sided pairs, so one side survives the cull.

## Rasterizer

- The image is split into square tiles, at most 64x64. The target is about 1024 tiles, so small outputs use smaller tiles (32px at a 1024x1024 internal image, 8px at 256x256); `tiles` therefore stays independent of worker count.
- Each tile owns an RGBA f32 color buffer and an f64 depth buffer.
- Triangles are rasterized with edge functions and barycentric weights.
- Depth is interpolated linearly, which is correct for orthographic projection.
- Opaque and cutout triangles run first and write depth.
- Cutout fragments with alpha `< 0.5` are discarded.
- Textured fragments sample the texture, multiply by tint, face shade, and AO, then apply the same cutout/translucent rules.
- Translucent triangles are sorted far-to-near per tile and blended without writing depth.
- Solid backgrounds are filled before rasterization; transparent backgrounds start at `[0, 0, 0, 0]`.
- Final RGBA8 conversion clamps and rounds; fully transparent pixels are written as zero RGB.

### Row spans

Each edge function is affine in screen x on a fixed scanline, so the rasterizer solves the three zero crossings to bound the row, then walks the two endpoints in with the exact per-pixel edge test. A row only visits the pixels inside the triangle instead of the whole bounding box. Barycentric weights, depth, and color interpolation still use the same expressions in the same order, so accepted fragments are bit-identical while most rejected pixels are never visited. `pixelsTested` counts the fragments that remain after this clipping.

### Projection precision

The CPU projection table stores screen points as f64 by default. `--precision fast` stores them as f32, which shrinks `QuadRender` from 128 bytes to 80 bytes and reduces projection writes and tile reads. The exact path remains the byte-exact reference; golden PNGs and hash comparisons should stay on `exact`. Fast mode also stores depth as f32 and can change edge coverage and nearest-neighbor texture sampling on a small fraction of pixels. On the client-jar fixtures it changed 0.028% of pixels for `000002` (max channel delta 21) and 6.4% for `000001` (max delta 180, 73 alpha pixels). Use it for previews and throughput, not for exact parity.

### Untextured triangles

The triangle loop is monomorphized on whether the quad has a texture. The untextured specialization drops the per-pixel texture-sample branch and UV interpolation entirely. On the 77.6M-quad color-only fixture, the 1024x1024 supersample-2 render dropped from 4.1 s to 3.9 s with identical output.

### Block entity NBT

`render` retains `TileEntities` by default, including sign text. Pass
`--ignore-block-entity-nbt` to omit that payload. If the stream ends inside
`TileEntities`, skipping can recover the preceding block data while discarding
later records.

### Compact mesh attributes

The mesh stores fixed-point attributes instead of full floats. Texture coordinates are Q12 (`i16`); the builder emits UVs on a 1/16 or 1/32 grid for the tested material sets, so the round trip is exact. Ambient occlusion is one of four levels. Quads also share their color, normal, texture, and shade, which the builder already emits once per quad. Reconstruction uses the same float expressions as before, so rendered output is bit-identical.

| Structure                  | Before | After |
| -------------------------- | ------ | ----- |
| `Vertex`                   | 36 B   | 16 B  |
| `Quad`                     | 148 B  | 64 B  |
| projected quad table entry | 200 B  | 128 B exact / 80 B fast |
| translucent triangle       | 160 B  | 72 B  |

Grid quads use the 64-byte packed form; fluid and rotated quads add per-page float position/normal side-table entries. The projected table is 128 bytes per quad on the exact path and 80 bytes with `--precision fast`.

### Geometry table

Opaque and cutout geometry is projected once per quad and stored in a compact quad table (about 128 bytes per quad on the exact path, 80 bytes with `--precision fast`: four screen points, one color and shade pair, four AO levels, four Q12 UVs, texture id, layer). Triangles are formed only while a tile rasterizes a quad, so the render table is roughly half the size of storing two full triangles per quad. Translucent triangles are kept separately because they need a per-tile depth sort. Output stays byte-identical.

Measured on the 370x370 fixture at 1024x1024 and supersample 2: peak memory dropped from 19.6 GB to 6.3 GB and render time from 13.5 s to 4.0 s; the PNG hash did not change.

### Page streaming

When the projected quad table would be larger than the persistent tile buffers, the rasterizer streams mesh pages instead. It projects a chunk of pages, bins them to the tiles they touch, renders those tiles into buffers that stay resident for the whole image, and drops the chunk. Only one chunk of geometry is alive at a time. Output is byte-identical to the table path.

Chunks are sized by projected quad count rather than page count, because page sizes differ by orders of magnitude between meshes; a page-count cap would spawn a worker scope per handful of fine-grained pages. Within a chunk, scoped workers project contiguous page slices and bin the result; the projection workers are joined, then the touched tiles are rasterized in parallel. Slice and part order follow page order, which keeps the draw order and therefore the output deterministic, and a projection panic propagates instead of leaving a barrier waiting forever.

Historical full-mesh comparison, measured before the review fixes on the test host at 1024x1024 and supersample 2:

| Scene          | Peak working set | Wall   | Render |
| -------------- | ---------------- | ------ | ------ |
| `000002` exact | 6.3 GB           | 30.4 s | 4.0 s  |
| `000001` exact | 18.9 GB          | 36.6 s | 10.1 s |

Both used to need the full per-quad table (13.5 GB and roughly 45 GB respectively). A small-scene equality test forces streaming and compares RGBA and statistics against the table path.

### Banded CPU PNG output

For `render --backend cpu --band-rows 64` the camera and tile grid are fitted
once for the whole image. Page batches are projected in order. Opaque and
cutout quads are assigned to the bands they touch, and can spill to private
temporary files. Translucent triangles retain the global tile ordering and
spill format. Each band resolves a clipped window of those tiles and feeds
complete supersample groups to the original downsampler. Projection counters
are collected once. Pixel counters cover disjoint rows.

The output writer uses one adaptive filter history and one continuous zlib
stream across all bands. It backpatches the IDAT length in a seekable sibling
temporary file, then publishes the completed PNG. A failed write leaves an
existing target intact. The CLI returns the original CPU statistics.
`BLOCKSCOPE_STREAM_TIMING=1` reports pixel capacity, opaque spool bytes,
replayed quads, timings and whether the translucent path spilled on stderr.

At output width W, supersampling S and band height B, live pixel capacity is
bounded by `28 × W × B × S² + 4 × W × B` bytes. Geometry, textures, compression,
bin lists and temporary disk are separate. Small bands can increase repeated
reads. Full-frame callers of `StreamingRenderer::finish` still keep at least
`4 × width × height` bytes of resolved RGBA. See [measurements](/performance#banded-cpu-png).

### Mesh page cache

Culling and ambient occlusion used to resolve the same block and its neighbours through the region index and the material catalog for every model quad. The builder now resolves a 16x16x16 page plus its one-block border once, then serves culling and AO from an array. Each region palette is also resolved to an immutable material table up front, so the inner loop indexes by palette id instead of hashing a block-state key and cloning a model `Arc`.

The grid also caches one occlusion bit per cell and converts culling and AO offsets to flat index deltas, so the inner loop does not re-check page bounds or chase the palette table. A full-cube block whose six neighbours all occlude is skipped without visiting its model quads. Equal states are assigned one canonical id across regions, so the existing same-state culling still works across region and page boundaries. Region order and y/z/x block order are unchanged; mesh statistics and PNG output stay byte-identical for dense scenes.

Page discovery scans the packed block stream once and indexes only pages that contain a non-air block. Sparse structures therefore no longer scan empty pages or count them against `max_pages`; a scene with no air keeps the bounding-box fast path. `blocksVisited` now counts cells in indexed pages, so an all-air mesh reports zero visited blocks.

Each worker estimates the next page's capacity from the median of the last eight quads-per-non-air-block ratios plus a 15% margin. Growth adds a quarter of the current capacity instead of doubling, and a page that still ends up far below its reservation is shrunk. On `000001` the mesh pass dropped from 4.0-4.3 s to 3.1-3.2 s and the resident mesh from 10.7 GB to 7.9 GB; `000002` dropped from 310 MB to 261 MB while the mesh pass moved from 0.20-0.21 s to about 0.22 s.

Measured on the test host with the color-only catalog, 1024x1024, supersample 2, 12 threads:

| Scene                        | Before mesh | After mesh  | Before/after render | Peak working set  |
| ---------------------------- | ----------- | ----------- | ------------------- | ----------------- |
| `000001` exact, 77.6M quads  | 17.3-20.4 s | 5.7-5.9 s   | 4.6 s / 4.0 s       | 7.16 GB / 7.16 GB |
| `000002` exact, 50.7M blocks | 11.7 s      | 0.24-0.25 s | 0.21 s / 0.19 s     | 471 MB / 497 MB   |

The page cache costs about 53 KB per worker and does not change the mesh representation, so peak memory is still dominated by the resident `Mesh`. The PNG SHA-256 values for both exact fixtures were unchanged.

### Streaming mesh construction

`--stream-mesh` builds 32-page chunks and drops each chunk after rendering. `render` and the CPU `serve` path buffer small chunks until 150,000 quads before handing them to the streaming renderer, so page-dense meshes do not pay a projection and tile barrier per 32-page chunk; larger chunks pass through unchanged. The page capacity hint is kept across chunks, and per-tile bin lists reuse their allocations while large lists are shrunk on reuse to bound the peak. The full `Mesh` is never materialized. The default is `auto`, which streams like `on`; `--stream-mesh=off` opts back into the full mesh, and `--stream-mesh` or `--stream-mesh=on` forces streaming. Multiple views rebuild the streamed mesh once per view.

Translucent triangles stay in memory below 262,144 entries. Above that, the streamed renderer writes exact 76-byte records to temporary bucket files and processes one bucket at a time, so the tile sort still produces the same image without retaining every triangle. The temporary directory is deleted at the end of the render.

Measured end to end on the test host (parse + mesh + render + PNG, 1024x1024, supersample 2, 12 threads, color-only materials). Both columns were re-measured after the review fixes on 2026-10-28:

| Scene          | Peak working set (full mesh / streamed) | Wall (full mesh / streamed) |
| -------------- | --------------------------------------- | --------------------------- |
| `000001` exact | 7.68 GB / **433-435 MB**                | 11.94 s / **11.1-11.4 s**   |
| `000002` exact | 461 MB / **182 MB**                     | 0.78 s / **1.39 s**         |

The `000001` color stream was measured three times; the variation is host noise, not a review regression (the pre-review binary measured 11.65-11.75 s). The streamed and full-mesh PNG SHA-256 values are identical for both fixtures; for `000001` the streamed hash is `0D7F4FE90A6EA7637890EBE786109C98C1420DC8EDA9C9F238B13B1072B6610A`.

### Triangle binning

Before rasterization, each triangle is inserted into every tile its screen-space bounding box covers. A tile only visits its own candidate list instead of the whole mesh. Bins preserve triangle order, so rendering stays deterministic.

### Parallel tiles

Tiles are independent. The rasterizer takes work from a shared atomic cursor and spawns up to `threads` scoped workers; each worker owns its tile color and depth buffers and returns a finished tile. Results are sorted by tile index before assembly, so pixel output and statistics do not depend on scheduling order.

The tiling is an implementation detail: every pixel sees the same candidate quads in the same order, so shrinking tiles does not change the image. The rasterizer therefore targets about 1024 tiles instead of always using 64x64. A fixed 64px tile leaves only 16 tiles at 256x256 and 64 at 512x512; with 12 workers the slowest runs two tiles while the rest idle, and small previews came out slower than 1024x1024. At a 1024x1024 internal image this yields 32px tiles, which measured faster than 64px; at 2048x2048 it keeps 64px, which measured faster than 32px. Measured on the 77.6M-quad fixture at 12 threads:

| Output         | Tiles before/after | Render before/after       |
| -------------- | ------------------ | ------------------------- |
| 256x256, ss1   | 16 / 1024          | 5.7-6.4 s / **3.1-3.2 s** |
| 512x512, ss1   | 64 / 1024          | 4.5-4.6 s / **3.1-3.2 s** |
| 512x512, ss2   | 256 / 1024         | 3.8 s / **3.2 s**         |
| 1024x1024, ss1 | 256 / 1024         | 3.7 s / **3.2 s**         |
| 1024x1024, ss2 | 1024 / 1024        | 4.1 s / **3.9 s**         |

The 1024x1024/ss2 row keeps the same tiling; its difference comes from the textured/untextured triangle specialization described below.

The `tiles` statistic reports the effective tiling. It stays independent of the worker count because the target is fixed.

`threads = 0` chooses `available_parallelism()`. The default is 0.

### Parallel views

When a complete mesh is available and a request has multiple yaw angles, views render concurrently. The `threads` budget is split across the views in a batch, so `12` threads and two views means about six threads per view. Outputs keep the requested view order. Batches are also capped by a 256 MiB output-byte budget, and each view is written and released before the next batch. At 1024x1024 and 2048x2048 the thread budget still decides the batch size, so normal parallelism is unchanged; very large outputs trade concurrent views for bounded memory. Streaming mesh mode remains sequential and rebuilds the mesh per view.

### Supersampling

`supersample` renders at `width * factor` by `height * factor`, then box-filters down to the requested output size. The filter works in premultiplied alpha so transparent edges do not darken. Supported factors are 1-4; default is 2. `max_supersampled_pixels` limits the internal buffer separately from the output pixel limit.

## Lighting

Two profiles are available:

### `flat-v1`

All face orientations use the same brightness. AO is ignored. This is the fastest and most uniform profile.

### `simple-ao-v1`

```text
shade = 0.55 + 0.45 * max(dot(normal, light_dir), 0)
color = block_color * shade * vertex_ao
```

`light_dir` is a fixed normalized direction `[1, 2, 1] / sqrt(6)`. Vertex AO is computed in the mesh builder from the three neighboring cells at boundary corners. Interior and cross quads default to `ao = 1.0`.

This is an approximation. It does not run Minecraft sky/block light propagation, shadows, or biome tinting. It is stable and deterministic.

## Options

| Option                                   | Default      |
| ---------------------------------------- | ------------ |
| width                                    | 1024         |
| height                                   | 1024         |
| yaw                                      | 45°          |
| elevation                                | 30°          |
| background                               | transparent  |
| lighting                                 | simple-ao-v1 |
| tile size (maximum; targets ~1024 tiles) | 64           |
| padding                                  | 16 px        |
| supersample                              | 2            |
| threads                                  | 0 (auto)     |
| texture filter                           | nearest      |
| precision                                | exact        |
| max pixels                               | 16,777,216   |
| max supersampled pixels                  | 33,554,432   |

Validation rejects zero dimensions, dimensions above 4096, elevation beyond ±89.9°, non-finite values, padding that leaves no drawable area, and outputs above the pixel limit.

For CLI rendering flags, multi-view output naming, and options reference, see [CLI Reference - render](/user/cli). Resource limits and `--force-limits` behavior are detailed in [Limits and Security](/user/limits).

## Benchmark

```powershell
cargo run -p blockscope-cli --release -- bench path\to\model.litematic --iterations 5
cargo run -p blockscope-cli --release -- bench path\to\model.litematic --width 2048 --height 2048 --supersample 2 --json
```

`blockscope bench` parses and meshes once, then renders and PNG-encodes `--iterations` times. It reports min/median/mean/max for render, PNG, and their sum, plus mesh and render counters, buffer sizes, and peak RSS on Linux and macOS (`null` on Windows and other platforms).

Allocation-peak baselines and the streamed-versus-full-mesh diagnostic live in [Performance Baselines](/performance).

For rasterizer-only scaling, use the synthetic example:

```powershell
cargo run --release -p blockscope-render --example tile_bench -- --iterations 5
cargo run --release -p blockscope-render --example tile_bench -- --width 2048 --height 2048 --supersample 1
cargo run --release -p blockscope-render --features gpu --example tile_bench -- --backend gpu --iterations 5
```

It prints single-thread, two-thread, and auto-thread timings. With
`--features gpu`, `--backend gpu` measures the offscreen path including readback
and resolve. See [Performance Baselines](/performance) for measured GPU and
CPU comparisons.

Reference run on a 12-core Windows host (`tile_bench` synthetic scene, 96,882 quads, 1024x1024 output, supersample 2, median of 3): 1 thread 300 ms, 2 threads 174 ms, auto threads 81 ms. Treat these as a scaling sanity check, not a CI threshold.

Measured and rejected on the same host:

- Replacing `chunks_mut(..).skip(row_start)` with a pre-sliced row iterator: within run-to-run noise.
- Greedy merging on the 77.6M-quad stress fixture: 77.58M to 77.45M quads (-0.16%) for about 1 s more mesh time, so it stays opt-in.
- Front-to-back opaque ordering: pixel writes are about 12% of render time (supersample 1 vs 2 on the same scene), so sorting cost is unlikely to pay back.

## Render Statistics

`RenderStatistics` records:

- output width/height, supersample factor, and internal dimensions;
- the backend that produced the image (`backendUsed`);
- tile count;
- total triangles and culled backfaces;
- opaque/cutout/translucent triangle counts;
- textured triangle count;
- pixels tested (fragments inside the clipped row spans) and pixels written.

Golden PNGs for cube, partial shapes, water, negative coordinates, AO, textured cube, stairs, cutout, glass, and chest live in `fixtures/golden/render/`. Regenerate them with `UPDATE_GOLDEN=1` after an intentional renderer change. Textured goldens use project-owned synthetic assets only.

## Known Limitations

- Multi-view output writes separate PNGs; it does not compose a contact sheet.
- Textures require a user-provided resource pack or client jar.
- No mipmaps; nearest or bilinear sampling only.
- No shadows, full light propagation, or emissive bloom.
- Fluid surfaces use the still texture; flow animation and the water overlay are not reproduced.
- The built-in redstone dust model does not fold connection directions into its flat plane; textured renders use the pack model for that.
- Translucent sorting is per tile and approximate.
- The CPU path keeps PNG encoding on the calling thread; tile rasterization and mesh page builds are parallel. The optional GPU path is not byte-exact.
- Texture coordinates are Q12 fixed point; UVs outside [-8, 8) are clamped.
- Color management is approximate; output is treated as sRGB.
- Golden PNGs cover small synthetic scenes, not large real structures.
- Performance thresholds still need a real workload and deployment target.

## Determinism

Given the same Scene, Mesh, options, and renderer build, the RGBA buffer and PNG bytes are deterministic. Triangle order follows page/quad order, translucent sorting is stable, and the worker count does not change the output. Statistics are accumulated in tile order after workers join.
