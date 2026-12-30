---
title: "Rendering and PNG Output"
description: "Orthographic projection, CPU/GPU/DDA visibility and transparency, pixel budgets, and PNG output semantics."
---

The rendering pipeline projects scene geometry, resolves visibility and transparency, downsamples internal samples, and encodes PNG output. CPU, GPU, and experimental DDA paths differ in precision and blending; backend selection and projection precision are independent options.

This reference configuration renders a building with a pool and stone steps to a 512 × 512 transparent PNG using the CPU and exact projection:

```bash
blockscope render scene.litematic --backend cpu --precision exact --width 512 --height 512 --supersample 2 --output reference.png --json
```

The image has 512² output pixels; framing, visibility tests, and texture sampling use a 1024 × 1024 internal canvas. Image comparisons require matching `backendUsed`, `internalWidth`, `internalHeight`, and `renderReport.renderBounds` from stdout before evaluating water colors or stair edges. The default `--backend auto` chooses between CPU and GPU. `--precision exact` alone does not force CPU execution.

## World coordinates and sample projection

The camera uses orthographic projection. Yaw 0° looks north from the south (+Z), 45° looks from the southwest, and 225° looks from the northeast. The defaults are 45° yaw and 30° elevation. A vertex's world position is `MeshPage.origin` plus its page-local position.

`Camera::new` uses `RenderOptions.render_bounds` when supplied and `Scene.bounds` otherwise. Render bounds can include protruding models and supplemental geometry without changing the original scene. For example, a banner in a single cell can extend above that cell even without block-entity NBT. When streaming the mesh, the CLI checks models that could extend the bounds before drawing, without retaining a full mesh just to frame the scene.

Let `W` and `H` be the output dimensions, `S` the supersampling factor, and `C` the center of the render bounds. Convert yaw `y` and elevation `e` to radians. The default fit projects the eight bounding-box corners onto the camera's right and up axes to find spans `dx` and `dy`. The padding `p` is 16 output pixels on each side:

```text
F = normalize([cos(e) sin(y), -sin(e), -cos(e) cos(y)])
R = normalize(cross(F, [0, 1, 0]))
U = cross(R, F)
k = S × min((W - 2p) / dx, (H - 2p) / dy)
q = world - C
x = W × S / 2 + k × dot(q, R)
y_screen = H × S / 2 - k × dot(q, U)
depth = dot(q, F)
```

Screen Y runs opposite to `U` because PNG coordinates start at the top left. Smaller depth is closer. The plane through `C` has depth zero, so negative depths are visible. `--sphere-fit` replaces both spans with the bounding sphere's diameter. This keeps scale constant during an orbit but can leave more space around a still. Library callers can override the center with `camera_target` and multiply `k` by a positive `camera_zoom`.

The default output is 1024 × 1024 with `S = 2` and a transparent background. `S` ranges from 1 to 4. Each dimension must exceed twice the padding and cannot exceed 4096. Angles must be finite, with elevation within ±89.9°. The default limits are 16,777,216 output pixels and 33,554,432 internal samples. For example, 4096² at `S = 2` exceeds only the latter. Bands do not bypass validation. `--force-limits` relaxes the pixel counts, not the dimension cap. See [Resource limits](/user/limits).

## Surface preparation

The mesh builder divides the scene into 16 × 16 × 16 block pages. Workers read models from an immutable material snapshot and use a one-block border to evaluate occlusion and vertex ambient occlusion (AO). Page order, not worker completion order, determines which coplanar surface draws first. Blocks use built-in colors without external assets. See [Resource-pack materials](/textures) for texture and model sources.

- **Water and lava.** Source and falling columns have height `8/9`, levels 1–7 have height `(8 - level) / 9`, and a column with the same fluid above has height 1. Adjacent columns of the same fluid omit shared faces. Each top corner uses a weighted average of nearby columns, with weight 10 for source-height columns and 1 for lower columns. A pool edge need not be exactly `8/9` high. Waterlogged partial blocks retain their model and add a water surface. The renderer uses still textures, without flow animation or the water overlay.
- **Redstone wire.** Both the built-in plane and pack tint use `power=0..15`. The built-in plane does not depict connection directions. The resource-pack model supplies that shape.
- **Textures and lighting.** UVs use Q12: round `uv × 4096` and clamp to `i16`, giving a range of `[-8, 8)`. Sampling defaults to `nearest`; `--texture-filter linear` uses bilinear filtering. Neither uses mipmaps. The default `simple-ao-v1` sets `shade = 0.55 + 0.45 × max(dot(normal, [1,2,1] / √6), 0)` on shaded faces and 1 otherwise. Vertex RGB is multiplied by `shade` and one of four AO levels, then interpolated and multiplied by the texture color. Lighting does not change alpha. `flat-v1` ignores orientation and AO. There is no sky or block light propagation, cast shadow, or bloom.

`mesh --greedy-mesh` merges compatible coplanar unit faces. `render` and `bench` accept this flag for compatibility and keep the original triangles: merging can change edge pixels and disables visibility filtering. The experimental DDA backend still rejects mesh flags. `--quantize-mesh` rounds off-grid positions to `1/1440` of a block where possible and can move edge pixels.

`bench` parses the scene once (`parseMs`) and prepares materials, bounds and backend once. Each iteration runs the same single-view mesh stream as default `render` and encodes a PNG in memory. `totalMs` sums streamed mesh generation, rendering (`renderMs`) and encoding (`pngMs`) per iteration. It excludes one-time setup, process startup and file output. `meshMs` includes preparation after parsing and median streamed build time, so do not add it to `totalMs`. `mesh` counts the final iteration's geometry; `meshBytes` is zero because no full mesh is retained. Use `peakRssBytes` for process memory where available.

## CPU visibility and transparency

CPU rasterization and DDA use the top-left rule for translucent triangles: samples on top and left edges are included, those on bottom and right edges are excluded. Exactly one triangle owns a sample on a shared edge or quad diagonal. Ordinary opaque and cutout triangles retain closed edges.

The rasterizer culls ordinary single-sided quads when `dot(normal, F) >= 0`. It bins projected faces into the screen tiles they overlap. The default tile side is `clamp(ceil(√(W × H × S² / 1024)), 8, 64)` internal pixels, independent of thread count. The example uses 32-pixel tiles. Each tile owns four `f32` color channels and an `f64` depth buffer.

1. Triangle edge functions narrow each scanline to a candidate span. The rasterizer tests coverage at `(i + 0.5, j + 0.5)` and interpolates attributes with barycentric weights. `pixelsTested` counts tested fragments; `pixelsWritten` counts writes. One location can be covered multiple times. Neither counter measures final visible pixels.
2. Opaque and cutout surfaces draw first. Cutout fragments with sampled alpha below 0.5 are discarded. Passing fragments write color and depth if closer than the stored depth. For ordinary surfaces at equal depth, the first write wins.
3. Each tile stably sorts translucent triangles far to near by the mean depth of their three vertices. A water fragment blends only if strictly in front of the steps, without writing depth. This order is approximate when two surfaces cross within a triangle. Special entity passes such as decals and eyes have their own depth and blending rules.

CPU rasterization and DDA share a depth formula for axis-aligned faces. For a face at `axis = a`, sample ray origin `O`, and a direction component not close to zero, `depth = (a - O[axis]) / F[axis]`. This prevents independent interpolation errors on coplanar triangles from letting water show through stone. Sloped faces still use interpolated depths.

`exact` stores ordinary opaque and cutout screen points in `f64` at 128 bytes per projected quad. `fast` uses `f32` at 80 bytes and can change edge coverage and nearest-neighbor sampling. Translucent triangles keep a separate `f64` sort key. In `exact` mode, vertices that round-trip relative to the rounded camera center retain their local positions for `f64` projection during binning and replay. Others use compact `f32` screen points, as in `fast` mode. `exact` identifies the regression reference, not a promise of double precision for every intermediate value.

## GPU backend

Build from source with `cargo build --release -p blockscope-cli --features gpu`. The release workflow enables GPU rendering on Windows, macOS, and Linux GNU. Linux musl and WebAssembly use the CPU. The offscreen `wgpu` backend rejects software adapters and does not need a display window.

`auto` uses the full mesh's quad count or a deterministic page sample before streaming. It compares costs using the internal pixel count, threads, views, streaming mode, and whether the device is already initialized. Small meshes, single views that cannot amortize setup, and scenes that fail precision or memory checks stay on the CPU. See [Performance](/performance) for calibration and measurements.

- **Precision.** The shader uses camera-relative `f32` coordinates. The GPU rejects a span over 16,777,216 blocks on any axis, or a distance over that limit from the camera center to either bound on that axis. Large absolute world coordinates alone do not rule out the GPU.
- **VRAM.** The working set is 60% of total VRAM. It covers internal color and depth targets, two optional transparency targets, row-aligned readback, upload staging, and the atlas. Windows queries dedicated memory through DXGI. Linux takes the largest readable VRAM total from sysfs, which can refer to another adapter on a multi-GPU host. Without a reading, the estimate is 2 GiB for discrete GPUs and 1 GiB otherwise. Set `BLOCKSCOPE_GPU_VRAM_BYTES` to a positive integer to override the **total bytes** before applying 60%. This is a budget, not a measurement of free VRAM.
- **Exceptions to an explicit request.** For ordinary scenes, `--backend gpu` returns `BACKEND_UNAVAILABLE` if GPU support or hardware is missing or the checks above fail. Before opening a GPU session, however, the CLI routes full meshes with camera-facing models (billboards) or special entity texture passes to the CPU. GPU-enabled builds draw projected end portals and gateways at static phase zero, without the gateway beam. Builds without GPU support route scenes that actually submit those materials to the CPU as well. Check `backendUsed`.

The offscreen session uploads opaque and cutout quads as 92-byte `GpuQuad` instances. The vertex shader expands each into two triangles. The process can reuse the device, pipelines, and material atlas. Sampling wraps inside each texture's rectangle so bilinear taps cannot bleed into a neighboring texture.

Translucent triangles are projected separately for each view. Up to 262,144 records stay in memory. Beyond that, the renderer spills to 128 temporary depth buckets, reads them far to near, and sorts each batch. Check `gpu.wboitUsed` to distinguish the two blending paths:

- With weighted blended order-independent transparency (WBOIT), two `Rgba16Float` targets accumulate color and remaining transmittance. The approximate color is `Σ(rgb × alpha × weight) / Σ(alpha × weight)`, with a depth-dependent weight. Combined alpha is `1 - Π(1 - alpha)`. The result is composited over the opaque image.
- Without WBOIT, the GPU blends premultiplied colors in submission order. A large bucket can span multiple batches, so do not assume one global sort across all transparent surfaces.

GPU parity is visual, not byte-for-byte. Even with identical alpha coverage, quantization, edge rules, and transparency can change colors. Historical driver comparisons did not meet the 0.1% differing-pixel target; that target is not a current guarantee. GPU output is not interchangeable with CPU golden images.

## Experimental CPU DDA

```bash
blockscope render scene.litematic --backend dda --width 512 --height 512 --supersample 2 --output rays.png --json
```

DDA casts one parallel ray per internal sample and skips empty grid regions hierarchically instead of building a full block projection table. The example has `rays = 1048576`. DDA requires one PNG file view, `--precision exact`, and `--stream-mesh auto`. It rejects greedy merging, position quantization, terminal output, and `--no-file`. Neither automatic selection nor the service protocol uses DDA.

Each 16³ section holds a local palette and a 64-bit mask, one bit per occupied 4³ subcell. Later regions take precedence in overlaps, even when they contain air. A face that protrudes from its source cell is also indexed in potential destination cells. Extending traversal does not itself change framing. The CLI separately computes render bounds for static models and supplemental geometry.

The walker checks adjacent cells at grid planes, edges, and corners. If roundoff puts a grazing ray's entry just after its exit, it visits the boundary once only if the entry point lies within all three closed intervals to coordinate-scaled tolerance. A nearly parallel ray counts as parallel only when it starts on the grid plane and the normal component is just roundoff. A ray starting off the plane can still reach a distant block.

For ordinary surfaces, DDA sorts actual intersections along each ray. It counts a shared quad diagonal once but can retain two distinct hits on a folded face. The nearest opaque hit or passing cutout ends the visible list. Nearer translucent layers accumulate front to back: starting at transmittance `T = 1`, each layer contributes `T × alpha × rgb`, then `T = T × (1 - alpha)`. Remaining transmittance applies to the terminating surface, or to the background if none exists. Hit order, shared edges, and projection precision can all make DDA differ from CPU rasterization.

The CLI prepares entity, item, and sign-text geometry before opening the output and calls `DdaRenderer::new_with_supplement`. The block-only library constructor `DdaRenderer::new` rejects retained entities or block entities with `DDA_UNSUPPORTED_CONTENT`. `--ignore-block-entity-nbt` omits details such as sign text. Truncated lists are rejected. See the [CLI guide](/user/cli) for asset requirements.

DDA JSON reports `supplementalGeometry`, `sectionsSkipped`, `subcellsSkipped`, and `cellsVisited`. `indexBytes` records the preparation allocation peak, `peakWorkingBytes` includes tracked worker memory, and `peakPixelBytes` reports pixel buffers separately. Adding them does not give process peak memory.

## Mesh, projection, and pixel memory

Mesh retention, projection batching, and pixel banding are independent decisions. With `--stream-mesh off`, the CPU can still project a full mesh in chunks. Page-by-page mesh construction can still retain a full frame of pixels.

For native CPU Exact views, `render` and `serve` can trace internal samples before building the mesh. A ray can stop inside an exposed opaque cube face or an opaque interior rectangle that survives neighbor culling. Skipped cells still affect neighboring faces, ambient occlusion and fluids. Skipped geometry contributes no triangles, backfaces, sample counts or mesh face charges. Counts can therefore vary by view and mode. Input and page limits, allocation budgets and limits on emitted geometry still apply.

Visibility scratch is capped at 128 MiB. Compact scenes use a shared bitmap; a cost estimate can skip tracing cheap views. Large or widely separated regions use projected screen tiles and a bounded region index. Rays skip gaps, and the mesh builder can discard a whole 16³ page before resolving its cells. For very low projected density the filter checks sample coverage without building a depth map. Later regions still win overlaps, including air. Worker count does not change the selected geometry, statistics or mesh quota outcome.

Grazing camera directions, extreme magnification, unsupported material passes, replaced models, greedy or quantized meshes use normal streaming. WASM, 32-bit targets, banded rendering and `--stream-mesh off` keep their previous counting rules. `BLOCKSCOPE_STREAM_TIMING=1` prints filter activation, times and geometry counts to stderr.

| Object | When it can be released | Costs and limits |
| --- | --- | --- |
| Mesh pages | The CLI defaults to `--stream-mesh auto`. `on` and the bare flag also stream. Block batches group up to 32 resolved pages by their estimated quad work; supplemental geometry replays in batches of at most 4,096 quads. | The multi-page batching threshold is 150,000 quads on native builds and 32,768 on bare WASM. A page above the threshold is built alone and remains subject to the remaining mesh quota. `off` retains the full mesh. |
| Streamed CPU draws | Native `render` and `serve` combine whole mesh batches up to 600,000 quads per draw with one or more workers. | An input batch with at least 150,000 actual quads draws alone. The draw limit does not change mesh admission or WASM. |
| CPU projection table | If `quad count × bytes per entry` exceeds `24 × W × H × S²`, even a full mesh is projected in chunks. Ordinary opaque and cutout records can be dropped after each chunk draws. | Color and depth persist across chunks. Translucent blending waits for opaque visibility. Native full-frame CPU streaming in `render` and `serve` defaults to 2,097,152 translucent triangles per view. The default is 262,144 for banded rendering and direct calls to the Rust renderer. Beyond the budget, 76-byte records spill to one temporary file in buckets of 8 × 8 screen tiles, preserving per-tile order on replay. |
| CPU pixels | `--backend cpu --band-rows B` processes `B` **output** rows at a time and writes PNG rows incrementally. DDA defaults to `min(64, H)` rows. | `B` must be between 1 and `H`. Manual bands require a single CPU or DDA PNG file view, not `auto`, GPU, terminal output, or `--no-file`. |

Greedy meshing records compact references to source faces and packs the output after merging. It checks a lower bound on output faces before storing candidates: standalone faces, new merge groups, and duplicate cells use the mesh quota, while an unused cell in an existing group can still participate in a merge. The final packed face count is checked as well.

CPU banding computes the camera and tile grid once. The rasterizer assigns opaque and cutout faces to every band they overlap, spilling to disk when necessary. Translucent faces retain the full image's tile order. Each band replays only the intersecting rows, keeping supersample groups intact. Smaller bands reduce pixel memory but can reread geometry. Set `BLOCKSCOPE_STREAM_TIMING=1` to see `pixel_bytes`, `spool_bytes`, `replayed_quads`, and `translucent_spilled` on stderr.

### Automatic band height from a pixel budget

```bash
blockscope render scene.litematic --backend auto --auto-policy cost --pixel-budget-mib 1 --width 512 --height 512 --supersample 2 --output bounded.png --json
```

The default policy is `existing`. `cost` requires `--backend auto`, a single PNG file view, and automatic band height. Only `cost` accepts `--pixel-budget-mib`, a positive integer. It checks whether the full-frame CPU pixel buffers fit using these byte counts:

```text
fullPixelBytes = 28 × W × H × S²
rowBytes       = W × (28 × S² + 4)
bandRows       = min(H, floor(pixelBudgetBytes / rowBytes))
```

Each internal sample reserves 16 bytes for color, 8 for depth, and 4 for RGBA8. Bands reserve 4 additional bytes per output pixel. Only when `fullPixelBytes` **exceeds** the budget does the CLI compute a band height and switch to CPU bands. If even one row cannot fit, it returns `OUTPUT_TOO_LARGE`. With no budget or enough room for a full frame, ordinary CPU/GPU selection still applies. The budget excludes geometry, textures, tile lists, compression, temporary disk, and VRAM.

The example reserves 28 MiB for a full frame and 59,392 bytes per band row, so 1 MiB fits 17 rows. On success, stdout reports `backendUsed` as `cpu`. A separate JSON line on stderr starts with `auto-decision `. Its `schemaVersion` is 2, both `executed` and the top-level `recommendation` are `cpu-banded`, and `bandRows` is 17. `mesh` reports `full` or `streamed` independently of banding.

**`dda.reference` is a historical comparison only. It never schedules a renderer.** Only scenes and settings close to the historical thin-slab samples get `dda.reason` set to `reference-only` and CPU/DDA time estimates from that model. Even `dda.reference.recommendation` of `dda` does not run DDA. Otherwise `reference` is `null` and `dda.reason` explains why. See [Performance](/performance) for the model's scope.

## Sample compositing and PNG encoding

For ordinary source-over blending, let `Cs` and `Cd` be straight source and destination colors, with alphas `As` and `Ad`. The result has `A = As + Ad × (1 - As)` and premultiplied color `A × C = As × Cs + Ad × (1 - As) × Cd`.

CPU rasterization and DDA first quantize internal samples to straight RGBA8, then box-filter each `S × S` group. Output alpha is `ΣA / S²`, and RGB is `Σ(A × C) / ΣA`. A zero alpha sum yields all zeros. The GPU reads a premultiplied RGBA8 target, sums the samples, then divides by alpha. For example, one opaque red sample and three transparent samples should produce `(255, 0, 0, 64)`, not dark red. This is not a full linear-light color management pipeline.

Banded CPU and DDA output share a row writer. One adaptive filter history and one zlib stream span all bands. The writer patches the IDAT length in a temporary file beside the destination, replacing the destination only on success. A failure leaves an existing file intact. The ordinary full-frame CLI path creates the output directly and does not offer that replacement guarantee.

## Multiple views and frame sequences

`--views 45,225 --output pool.png` replaces the single yaw and writes `pool-45.png` and `pool-225.png` in request order, not a contact sheet. The CLI accepts at most 64 finite angles and rejects duplicates by parsed value. Single-view `--json` returns an object. Multiple views return an array with `output`, `statistics`, and `renderReport` in each entry. Read `statistics.backendUsed` for the actual backend.

- CPU and GPU mesh streaming rebuild geometry for each view in sequence. A retained CPU mesh permits parallel batches that divide threads among views. The 256 MiB batch budget covers output RGBA buffers, not internal canvases. `--threads 0` uses available parallelism. An explicit count cannot exceed 256.
- With a retained GPU mesh, views share opaque and cutout uploads within a batch. Each view projects its own translucent faces. VRAM also limits batch size.
- Service protocol v6 streams PNG views unless `streamMesh` is explicitly `off`. See [Service mode](/user/service).
- Video uses a separate `GpuFrameSession` to reuse resident geometry. If session creation fails, `auto` can switch to CPU. External ffmpeg encoding is independent of rasterization. For MP4, `--encoder auto` probes hardware at the output size and falls back to `libx264`. An explicit hardware choice never falls back silently. GIF uses software encoding and two palette passes.

## Image-difference diagnostics

1. **CPU banding and scheduling.** With the same build, input, assets, and rendering options, `reference.png` and `bounded.png` should have identical bytes. Varying only CPU threads, mesh streaming, or manual band height should preserve that equality. Regression cases are in `crates/cli/tests/auto_cost.rs`, `band_output.rs`, and `crates/render/tests/render.rs`.
2. **Geometry and framing.** A translation or scale change requires comparing `renderReport.renderBounds` and supplemental geometry; `crates/cli/tests/base_bounds.rs` covers this behavior. A focused side-view coverage case in `crates/render/src/dda/tests/parity.rs` uses a 3 × 2 × 1 stone slab at 65 × 64, `S = 1`, yaw 90°, elevation 0°. In zero-based coordinates, pixel `(40,16)` should be covered and `(41,16)` transparent.
3. **Backend differences.** Within one DDA build, changing threads and band height should preserve PNG bytes; regression cases are in `crates/render/src/dda/tests/render.rs`. Cross-backend comparisons require decoded coverage, differing-pixel fraction, and maximum channel delta as separate measures. GPU cases in `crates/render/tests/gpu.rs` can skip without an adapter. The small synthetic golden images in `fixtures/golden/render/` do not replace validation on real scenes.
