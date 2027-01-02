# Changelog

[中文](CHANGELOG.md)

User-facing changes are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and versions follow
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Breaking changes

- Remove the experimental CPU ray backend. Use the default CPU renderer or select `--backend cpu` explicitly. The Rust API removes `blockscope_render::dda`, including `DdaRenderer`, `DdaLimits`, `DdaStats`, `DdaError`, and `check_scene`. The `auto-decision` diagnostic for `--auto-policy cost` moves to schema 3 and drops `model` and `dda`.
- Replace `blockscope render house.litematic` with `blockscope house.litematic`. The default is `house.png` in the current directory. Collisions use `house-2.png`, `house-3.png` and so on. Multiple views share a number, as in `house-2-yaw-45.png`. The summary and JSON `output` report the actual paths. Pass `-o render.png` to keep the previous name and overwrite behavior.
- Direct PNG output now selects an installed client jar automatically, which can change textures. Mismatch warnings name the game versions. Pin a file or folder with `--jar` (`--client-jar`) or supply `--assets`. Discovery does not affect the service protocol.
- Stills show each file’s size and dimensions, schematic counts, textures, timings and peak memory where available. Missing resources trigger a warning. Use `-q` (`--quiet`) for paths only or `--verbose` for details. Existing `--json` fields remain.

### Changed

- `--size` accepts `1080p`, `1440p`, `4k`, `8k` (7680×4320), `16k` (15360×8640), `32k` (30720×17280), a square edge or `WIDTHxHEIGHT`. The default remains 1024×1024.
- Local CPU PNGs accept 33–32768 pixels per side at 1–4× sampling. The default renderer writes large views in batches. Two 32K examples at 2× on a Ryzen 9 9900X took 0.71–2.63 seconds and 94–113 MiB peak memory, producing 18–307 MB files. Some viewers cannot open images this large. Large single-view CPU PNGs with `--stream-mesh off` use bands above the full-frame budget when either side exceeds 4096. Service, supervisor, Worker, animation and library defaults are unchanged.
- In single runs, S1 Heavy drew 1.6 ms faster at 1024 and 0.2 ms slower at 4K. A small house drew 0.1 ms faster at both sizes. All four PNGs matched the base byte for byte.

- Native full-frame CPU streaming in `blockscope FILE`, `bench` and `serve` now walks front to back and shares occupancy masks across views. Skipped hidden geometry is excluded from face quotas, triangles and pixel work. `meshMs` includes preparation; per-view indexing, drawing and statistics count toward `renderMs`.
- On this path `bench` reports non-air cells after overlap resolution in both `blocksVisited` and `blocksRendered`, and unknown cells among them in `unknownBlocks`. Earlier counts depended on candidate pages and visibility filtering. `pages` now counts block pages hit by samples plus supplemental pages. Previously, block pages counted when they produced geometry.
- Worker images still use bounded geometry batches. CLI and service `off` still retain the full mesh.
- Service protocol v6 defaults PNG `streamMesh` to `auto` for every view. Update v5-only clients and send `"streamMesh": "off"` to retain the former default.

### Fixed

- Hanging signs using legacy textures now show their chains from both sides. Gaps between links reveal the blocks behind them instead of punching transparent holes through the image.
- Camera-facing block, item and text displays now rotate as whole models around their entity positions. Vertical mode keeps the saved pitch and horizontal mode keeps the saved yaw, as in Minecraft. This restores missing surfaces such as rails and removes stray lines across glass. Outlines, placement and shading can change.
- A block entity with a missing or invalid position no longer stops the whole render. The CLI reports how many it skipped. Signs without a valid position appear blank.
- `--force-limits` now carries the requested page budget into double-chest lookups. Local size errors retain their codes and explain when a trusted file can be retried with higher limits.
- Rendering uses the nearest supported entity settings for out-of-range schematics, resolves renamed entity textures and blocks against the resource pack, and reads legacy cauldron water levels. Official support remains 1.20–26.3.
- Walls with no post or sides no longer show a stray post or report a missing model. Correct fallback texture names for brick and tile walls, stairs, and slabs.
- Fill missing vanilla block properties using the region's data version so quartz pillars and deepslate no longer show side textures on top. Explicit values are preserved.
- CPU rendering now blends translucent surfaces only once at shared edges and quad diagonals. PNG pixels can change where a sample lies exactly on an edge.

## [0.6.1] - 2026-12-29

### Fixed

- Make golden manifest regression inputs independent of release versions so
  version bumps no longer fail the publication gate. Golden tests use a fixed
  parser-version input; a separate CLI assertion checks the current package
  version. All other golden fields and the complete JSON comparison stay intact.
- Retain the entities, experimental DDA, automatic CPU/GPU selection and 3D GPU
  library sessions documented in [0.6.0](https://github.com/Linvin-1233/Blockscope/releases/tag/v0.6.0),
  without changing rendering behavior. Preserve the published `v0.6.0` tag.

[Full Changelog](https://github.com/Linvin-1233/Blockscope/compare/v0.6.0...v0.6.1)

## [0.6.0] - 2026-12-29

### Added

- Entity rendering: read saved positions, rotations and NBT from `.litematic`
  files and resolve versioned models, materials, variants and static poses.
  Registered mobs, armor stands, dropped items, item frames, paintings, vehicles
  and display entities can include item, block and text attachments. `render`,
  `mesh`, `animate`, `bench` and `serve` include entity geometry; `inspect`,
  `stats` and manifests report entity counts.
- Block-entity details and text: retain block-entity NBT and draw supported
  details such as sign text, including front/back text, dye colors, glowing
  outlines and `text_display` content. The text layer supports JSON components,
  legacy `§` formatting, font assets, wrapping and alignment. `--no-entities`
  and `--no-block-entity-details` control the two content layers independently;
  `renderReport` reports content, resources and diagnostics.
- Item models: support legacy `tag` and modern `components` stacks, legacy model
  overrides and 1.21.4+ model trees, generated/cuboid geometry, display
  transforms, tints and supported special models for dropped items, equipment
  attachments and display entities.
- Experimental CPU DDA backend: opt in with `--backend dda` for hierarchical
  ray traversal that skips empty regions and provides an alternative visibility
  and transparency path for a single-view PNG.
- Banded CPU PNG output: `--backend cpu --band-rows N` writes rows incrementally
  to reduce pixel-buffer memory. It does not remove scene, geometry or material
  memory costs or bypass output-size limits.
- Interactive 3D GPU library sessions behind the `blockscope-render` `gpu`
  feature: `GpuFrameSession::new_interactive`, compact WBOIT and
  `PageResidencySession`. Compact geometry, frustum/face-group culling, a shared
  resident arena and page caching support repeated camera updates.
- GPU surface presentation for page-residency sessions, with supersample resolve
  and window-background composition on the GPU; captures still require explicit
  readback. Add bounded, cancellable background RAM geometry preparation,
  optional GPU timestamps and the `residency_profile` diagnostic example.
- Entity, item and model coverage, version-audit and visual-report tools for
  maintainers using local assets. Candidate data and generated reports do not
  grant human visual approval.

### Changed

- Refine the existing automatic CPU/GPU selection rather than introduce it:
  account for mesh size, internal pixels, threads, views, streaming, device
  initialization, precision and VRAM budgets. Default `auto` still chooses only
  CPU/GPU; the fixed cost model cannot guarantee the fastest backend on every host.
- `render --auto-policy cost --pixel-budget-mib N` can select CPU bands when
  full-frame CPU pixel buffers exceed the budget. `auto-decision` uses schema 2;
  `dda.reference` is only a historical reference-machine comparison, does not
  recommend based on CPU model and never schedules DDA.
- Reuse CPU workers with the same thread budget, reject ordinary backfaces early
  and reuse the camera origin. Resident GPU and upload paths reduce repeated
  commands and intermediate copies. Performance records apply only to their
  stated inputs, builds and hardware, not a cross-machine speed or frame-rate guarantee.

### Fixed

- Correct entity/item UVs, merged-atlas offsets, display transforms, saved
  equipment and selected static poses. Restore translucent geometry such as
  glass, water and ice in page-resident interactive previews.
- Correct coplanar axis-aligned CPU/DDA occlusion and grazing DDA hits. Preserve
  later legacy sign lines when the first is absent, and avoid retaining a full
  mesh solely because base models extend outside their blocks.
- Fix supervisor handshakes, worker reaping and missing/duplicate shutdown
  results. Bound ffmpeg waits, isolate multi-view task panics and reject
  duplicate view angles that would overwrite the same output file.
- Accept SlopeCraft 5.x zero padding in `BlockStates` with a warning. Raise the
  default decompressed NBT limit to 512 MiB; `--force-limits` also raises
  entity-mesh and NBT-tag limits.

### Compatibility and limitations

- **Service protocol v4 → v5:** check `hello.protocolVersion`. v5 enables
  entities and block-entity details by default, adds per-request
  `includeEntities` / `includeBlockEntityDetails` and `renderReport`, and
  separates cache entries by content flags. Service requests needing supplemental
  geometry cannot stream meshes; use `streamMesh: "off"`. The CLI retains a full mesh.
- **Breaking Rust APIs (0.x):** `MeshPage` gains `instances`, `Mesh` gains
  `states` / `state_names`, `MeshBuildOptions` gains `structured`, and
  `RenderStatistics` gains fields. Update explicit struct literals.
  `MeshBuildOptions` can use `..Default::default()` to retain default behavior;
  structured output cannot be combined with greedy merging. New statistics use
  serde defaults, which do not imply Rust struct-literal source compatibility.
- Minecraft models, textures and fonts are **not bundled**. Supply a legally
  obtained client jar or resource pack. Missing resources can cause fallbacks,
  skipped content or diagnostics; successful output does not imply complete assets.
- Rendering uses saved static state, not game simulation or reconstructed
  transient animation. Players are outside the entity scope. The 26.2 non-player
  ID inventory and 1.20.1 base-geometry audit do not certify every version,
  variant, animation, shader, block entity or final visual result.
- DDA remains experimental and requires a single-view PNG with
  `--precision exact --stream-mesh auto`. It rejects terminal output,
  `--no-file`, greedy merging and quantization, and is absent from `auto` and
  the service protocol. Scenes that replace base block geometry return
  `DDA_REPLACEMENT_UNSUPPORTED` and require CPU rasterization. Hits, edges and
  transparency order can differ from CPU rasterization.
- Interactive 3D is exposed through GPU library sessions and development
  diagnostics only. The standalone GUI remains a local, unreleased tool; this
  version ships neither a general desktop client nor a `blockscope view` command.
  Compact interactive sessions explicitly reject unsupported billboard content.
- GPU and CPU output need not be byte-identical. For byte comparisons, fix the
  build, inputs, assets and settings and select `--backend cpu --precision exact`.

[Full Changelog](https://github.com/Linvin-1233/Blockscope/compare/v0.5.2...v0.6.0)

## [0.5.2] - 2026-11-10

### Changed

- Rename the library crates to the `blockscope-*` namespace.

## [0.5.1] - 2026-11-09

### Changed

- Add the project to crates.io.

## [0.5.0] - 2026-11-07

### Added

- GPU performance path: compact `GpuQuad` instances with shader-side camera
  transform and UV decode, page streaming, a process-wide texture atlas cache,
  and bounded-memory translucency using coarse depth buckets plus WBOIT.
  Single-view GPU streaming and shared-upload multi-view sessions are
  available.
- `render`, `bench`, and `serve` now default to `--backend auto`. The policy
  considers the hardware adapter, CPU thread count, mesh size, resolution,
  streaming mode, and the 60 percent VRAM budget; small or uncertain scenes stay
  on the CPU. `cpu` remains the byte-exact explicit override.
- `serve` requests accept optional `streamMesh` (`off`/`on`/`auto`) for
  single-view GPU page streaming; `statistics.backendUsed` reports the backend
  that produced each image.
- Windows, macOS, and Linux GNU release archives enable the GPU feature; Linux
  musl and wasm remain CPU-only. Build the container image with
  `--build-arg GPU=1` for GPU support.
- `render`/`bench` accept `--sphere-fit`, which frames the scene's
  rotation-invariant bounding sphere so turntables and multi-view animations do
  not pulse closer and farther as yaw changes.
- Add the library-level `GpuFrameSession` frame loop: opaque/cutout geometry is
  uploaded once, then each frame only rewrites the camera uniform and
  re-projects the translucent layer, reusing GPU resources for video export.
- Add `animate` and the `litematic-video` crate: keyframed camera timelines,
  MP4/GIF ffmpeg encoding, a resident GPU frame session, and a per-frame CPU
  fallback.
- Raise `serve`/`supervise` to protocol v4 with MP4/GIF video jobs:
  `hello.video` capabilities, `animation`/`encoder`/`quality` request fields,
  `kind: "video"` results, `encodeMs`, and `--ffmpeg`. `supervise` adds
  `--video-timeout` (default 600 seconds) so video jobs are not limited by the
  60 second image timeout.
- `--encoder auto` now probes NVENC, Quick Sync, AMF, VideoToolbox, and VAAPI at
  the target output size in platform order, then falls back to libx264. An
  explicit hardware encoder that is unavailable returns `ENCODER_UNAVAILABLE`
  instead of falling back silently.
- Parse `YYYY-MM-DD-git-...` nightly ffmpeg version strings.

### Performance

- The GPU video frame session reuses its readback buffer and resolves directly
  from the mapped range, avoiding a 16 MiB copy per frame. On the 600-frame
  1024x1024 ss2 benchmark, peak process RSS fell from 260.2 MiB to 179.8 MiB and
  total time from 11.15 s to 9.69 s.
- The GPU video frame session extracts translucent geometry once, so the frame
  loop no longer scans every mesh page per frame. An interleaved A/B measured
  `projectUs` median 4.21 s -> 3.12 s and total time 11.51 s -> 10.61 s.
- NVENC quality is calibrated against libx264 as CQ 32/28/23. Medium output for
  600 frames drops from 21.2 MB to 13.3 MB, with static-frame SSIM 0.959 versus
  0.957 for libx264 medium.
- Mesh building caches each model quad's Q12 texture coordinates per resolved
  palette entry instead of re-encoding them for every emitted block. A
  full-mesh `000002` client-jar benchmark measured a 9.3% lower mesh median over
  16 alternating runs, with byte-identical PNG output.
- CPU streaming render now writes translucent spill data on a background thread
  and reads the next spill bucket while the current one is sorted. A controlled
  A/B on `000001` with the client jar measured about 5% lower render time with
  unchanged peak memory and the same PNG SHA-256. Off-screen quads and triangles
  no longer enter the tile bins, and the repeated tile bounding-box test is gone.
- CPU streaming render now accumulates small mesh chunks up to 150,000 quads
  before submitting them; `render` and the CPU `serve` path both use the batch.
  Projection and binning run in the same page pass, and tile-bin allocations are
  reused across chunks with a bounded retained capacity. The page capacity hint
  is now kept across chunks, cutting the `000001` client-jar mesh median from
  5.5 s to 3.0 s. Streamed `000002` color render dropped from 0.67-0.76 s to
  0.18-0.19 s, and `000002` with the client jar from 2.17-2.25 s to 1.85-1.93 s;
  `000001` client-jar total time fell from 16.6-16.8 s to 13.6-14.2 s.
  Translucent spill encodes each triangle once, and per-tile sorting uses an
  unstable sort with the original order as the tie-break. All three fixtures
  keep their previous PNG SHA-256 values; peak working set rises by about
  8-13%.
- CPU nearest-neighbor texture sampling now takes a fast path for UVs inside
  `0..1`, skipping the repeated `repeat` and modulo work. The `000001`
  client-jar tile stage fell by about 4% and the render median by about 2.7%;
  `000002` is within run noise and PNG hashes are unchanged.
- `render`/`bench` accept `--precision exact|fast`. The default exact path is
  unchanged; fast stores the CPU projection table as f32, shrinking `QuadRender`
  from 128 to 80 bytes and improving measured jar render time by about 5-16% at
  the cost of a small pixel difference. The GPU backend ignores it.
- Mesh `Quad` now packs page-local grid positions and axis normals; fluid and
  rotated geometry use per-page f32 side tables. Measured mesh memory fell by
  about 10-25% on the jar fixtures with byte-identical output, while mesh build
  CPU rose by roughly 20-25%.
- `--quantize-mesh` packs fluid and plant positions at 1/1440 block units
  instead of keeping float side tables. On the fluid-heavy `000001` fixture the
  compact mesh fell from 11.3 GB to 9.6 GB and the streamed render peak from
  566.6 MB to 543.8 MB, at the cost of 2.14% changed pixels; `000002` kept the
  same PNG hash and gained little. It is opt-in; exact mode remains the
  reference.

### Changed

- `litematic-mesh`'s public `Quad` fields changed: `vertices` and `normal` are
  gone. Read positions and normals through `MeshPage::quad_positions` and
  `MeshPage::quad_normal`, and UVs through `Quad::uvs`; embedders using the old
  fields need to migrate.
- Repository automation now lives in the Rust `xtask` crate (`cargo xtask
  <command>`), replacing the per-platform PowerShell/Bash scripts; CI no longer
  installs Node.
- Remove LOD entirely. `render`, `mesh`, and `bench` no longer accept `--lod`,
  and `serve`/`supervise` requests no longer have a `lod` field. Data-layer
  aggregation drops block entities, entities, and pending ticks and cannot
  preserve redstone or other block-level mechanics, so the scene LOD module,
  warning, and docs are gone. Use `--stream-mesh`, `--greedy-mesh`, and
  resolution controls for large structures instead.
- `render --stream-mesh=auto` is now equivalent to `on`; it always streams pages.
- `auto` may produce approximate GPU output. Select `cpu` when byte-exact
  output is required. The 96x96 parity scenes keep a maximum channel delta of
  1, but the differing-pixel ratio remains above the spec's 0.1 percent target
  and is recorded as not met in `docs/performance.md`.
- The `serve`/`supervise` protocol no longer carries LOD fields: `lod` and
  `lodMs` are gone from requests and results, `defaultLod` is gone from the
  supervisor hello, and cache entries are keyed by `inputHash` only. The
  protocol version is 4 (see the video job entry above).

## [0.4.1] - 2026-10-29

### Added

- An optional offscreen GPU rasterizer (`wgpu` with Metal, Vulkan, or D3D12):
  build with `--features gpu` and select it with `--backend cpu|gpu|auto`. The
  service protocol accepts `backend`, advertises `hello.backends`, and reports
  the backend that produced the image. The GPU path reuses a process-wide device
  and pipelines and supports texture atlases, cutouts, translucency, and
  supersampling. The CPU backend remains the default and the byte-exact golden
  and determinism reference.
- `bench` and the synthetic `tile_bench` example accept `--backend gpu` for
  CPU-versus-GPU rasterizer comparisons.
- Cloudflare Workers adapter (`blockscope-worker`) with configurable HTTP and
  CORS settings, PNG rendering from a `.litematic` request body, and an optional
  resource pack loaded from Workers Static Assets. Requests are validated and
  parsed before the pack is fetched, the body is read as an 8 MiB capped stream,
  and the parsed material set is cached per isolate. Windows builds use
  `scripts/build-worker.ps1`; CI checks the wasm target.

### Changed

- `--lod` no longer accepts `auto`; the factor must be explicit in `1..=16`.
  `render`, `mesh`, `bench`, and `serve` accept fixed numbers only. Data-layer
  aggregation cannot preserve redstone or other block-level mechanics, and
  choosing a factor from a memory budget silently changed the output, so the
  automatic mode is gone. Enabling LOD (a factor above 1) now prints
  `warning: Enabling LOD will result in a significant loss of detail` to stderr.
- `render` still defaults to `--stream-mesh=auto`. Without automatic LOD,
  `auto` is equivalent to `on` and always streams pages; `off` retains the full
  mesh.
- The `serve`/`supervise` protocol version is now 2: `lod` accepts only integers
  in `1..=16`, not `"auto"`.

### Fixed

- Fallback colors now inherit the base material for decorated block variants, so
  quartz pillars, stairs, and slabs render as quartz instead of the magenta
  unknown-block sentinel. Invisible blocks such as barriers are skipped instead
  of being painted.

- Terminal image output (`--terminal`) now fits the image to the visible grid
  instead of sending it at native pixel size, and prints the summary before the
  image so text can never scroll it out of view. Auto-detection falls back to
  half blocks inside `tmux`/`screen`, a warning is printed when stdout is not a
  terminal, and the iTerm2 encoder no longer sends invented `width=auto` /
  `height=auto` keys.

## [0.4.0] - 2026-10-28

### Added

- The CLI now has a shared terminal style layer: `--color auto|always|never`,
  `NO_COLOR` support, complete option lists, colored errors/warnings, and
  tidier human-readable output. Running `blockscope` without arguments shows a
  welcome screen with a text wordmark and exits `0`.
- `render`, `bench`, `mesh`, and `materials` show stderr progress on a terminal:
  mesh page counts and tile percentages for single-view rasterization, plus a
  view counter for multi-view renders. Progress turns off for pipes, `--json`,
  `CI`, or `--color never`, and never writes to stdout.
- The welcome wordmark steps down with the terminal width and height at print
  time, so narrow windows and split panes do not overflow; help text wraps to
  the terminal as well.
- Long-running progress bars reflow after a window resize instead of wrapping
  and damaging the terminal output.

### Fixed

- NBT lists, int arrays, and long arrays now check the remaining input before
  reserving memory. A tiny truncated file can no longer declare a huge length
  and force a multi-hundred-MiB allocation.
- Resource-pack directory and zip assets are bounded while reading or
  decompressing, so a zip bomb or oversized local file cannot be fully loaded
  before the size check.
- `Scene::new` rejects regions whose dimensions and packed state count disagree
  or whose palette is empty, preventing malformed embedder scenes from panicking
  in the mesh builder. `heap_bytes` now accounts for block entity NBT, so the
  serve cache budget no longer underestimates container data. Regions whose
  palette contains only air emit an `EMPTY_REGION` info diagnostic.
- `supervise` now uses a bounded input channel and a 1 MiB protocol line limit,
  providing real backpressure and rejecting overlong lines with
  `INVALID_REQUEST`.
- `supervise` derives its per-worker cache budget from the per-worker memory
  ceiling when `--cache-bytes` is not set, instead of letting every worker use
  half of the host's available memory.
- `supervise` hashes inputs on a dedicated thread, so queue admission returns
  `BUSY` before reading a file. A caller-supplied `input.hash` is reused for
  routing instead of hashing the file again.
- The streaming renderer no longer uses a barrier that could wait forever after
  a worker panic; projection workers are joined normally.
- Blockstate `x`/`y` rotations are normalized before negation, so `i32::MIN`
  no longer overflows in debug builds.
- Water and lava are no longer rendered as per-block staircase boxes. Meshing
  now reads the surrounding fluid columns and the cell above, computes the four
  top corner heights with vanilla's weighted averaging, hides internal faces
  between the same fluid, and promotes a column to a full block when the same
  fluid sits above it. Flowing surfaces are continuous slopes and no longer
  show seams from internal translucent faces.
- Waterlogged partial blocks now keep their own model and gain a matching water
  layer, including stairs, slabs, walls, leaves, signs, coral, and the
  always-water kelp/seagrass blocks. Waterlogged full opaque blocks skip the
  layer because it would be hidden; bubble columns use the fluid surface
  directly.
- Redstone wire no longer falls back to a magenta full cube in the built-in
  color catalog. It gets a flat 1/64-high dust plane and the same dark-red to
  bright-red `power=0..15` gradient as the textured path. The gradient is now
  square-root shaped so power 0 and 1 stay clearly distinct on thin dust lines.
  Resource-pack tint behavior is updated the same way.
- Regenerated the water golden PNG and added tests for fluid surfaces, shared
  fluid face culling, waterlogged blocks, redstone power, and builder-path
  consistency.

### Changed

- `serve` and `render --views` accept at most 64 angles. Multi-view batches are
  bounded by an output-byte budget and each view is written and released before
  the next batch, so memory no longer grows linearly with the view count.
- `serve` validates size, views, lighting, background, texture filter, and the
  output directory before parsing the input or building a mesh.
- The protocol now documents `input.hash` as a caller-asserted cache identity:
  cache hits trust it, cache misses re-read and verify the file.
- `render` now defaults to `--stream-mesh=auto`: fixed-LOD renders stream mesh
  pages, while `--lod auto` keeps the full mesh because selecting a factor needs
  one. `--stream-mesh=off` restores the full-mesh path; `--stream-mesh` or `on`
  forces streaming. This avoids the full-mesh peak for large scenes by default.
- Translucent `Triangle` projected points are now f32 and the always-translucent
  layer tag is gone. The depth-sort key remains f64, shrinking the struct from
  112 B to 72 B. On `000001` with the client jar and streamed meshing, peak
  working set dropped from 2.28 GB to 1.52 GB; golden PNG tests are unchanged.
- Streamed rendering now spills exact translucent records to temporary bucket
  files above 262,144 triangles and renders one bucket at a time. `000001` with
  the client jar drops from 1.52 GB to **618 MB** with an identical PNG SHA-256;
  the temporary directory is removed when the render finishes. Adds the
  `TEMP_STORAGE_FAILED` error code.

### Performance

- Chest states resolve their block-entity model before the blockstate model, so
  a resource-pack model that would be discarded is no longer parsed.
- Material snapshots no longer build fallback geometry for states that a
  resource-pack model replaces. `ColorBlockCatalog` gains `resolve_style`, which
  returns only color, layer, and coverage; pack models and chests use it and the
  fallback model is built only when it is actually rendered. The `ModelChain`
  cache now shares `Arc`s, and texture transparency is computed and cached at
  decode time. On `000001` with the 26.2 client jar (23,813 states,
  512x512/supersample 1), material snapshot drops from 2.6-2.7 s to about 0.6 s,
  `materials` from 3.1 s to 1.3 s, and total render from 18.6 s to 14.8 s.
  Statistics and golden PNGs are unchanged.
- Waterlogged layers add translucent faces for every visible waterlogged block.
  On the `000001` random stress fixture with about 3.2 million
  `waterlogged=true` states, 512x512 at supersample 1 render time rose from
  about 3.1 s to 5.2 s. Ordinary builds stay effectively unchanged; the
  measured rectifier detail test is still about 0.2 s at 4096x4096.

## [0.3.0] - 2026-10-27

### Added

- Add `--greedy-mesh`, which merges coplanar unit faces inside a page when they
  share the same normal, plane, material, lighting, and uniform ambient
  occlusion. This reduces quad counts and mesh memory on flat or repetitive
  structures. It is disabled by default because random-palette scenes gain
  little and still pay the merge cost.

### Changed

- `render`, `bench`, `serve`, and library callers now reject output dimensions above
  4096 pixels per side, matching the engine protocol document; the total pixel
  budget is unchanged. Previously only the pixel count was checked, so extreme
  aspect ratios could bypass the protocol contract.
- Mesh building now caches each 16x16x16 page and its border, and pre-resolves
  every region palette into an immutable material table, so culling and ambient
  occlusion are array reads. Each cell also caches an occlusion bit and offsets
  resolve to flat index deltas, so the inner loop does not re-check page bounds.
  A full opaque block is skipped when all six neighbours occlude it. On the test
  fixtures (1024x1024, supersample 2, 12 threads, color-only materials) mesh
  time drops from 17.3-20.4 s to 5.7-5.9 s for `000001` exact and from 11.7 s to
  0.24-0.25 s for `000002` exact. Mesh statistics and PNG SHA-256 values are
  unchanged.
- Mesh page discovery now indexes only pages that contain a non-air block.
  Sparse structures no longer scan empty pages or fail `PAGE_LIMIT_EXCEEDED`
  because their bounding box spans too many pages; scenes without air keep the
  bounding-box fast path. `blocksVisited` now counts scanned blocks in indexed
  pages, so an all-air mesh reports zero.
- `render --stream-mesh` builds 32-page chunks and renders them immediately,
  without retaining a full `Mesh`. On the test fixtures at 1024x1024 with
  supersample 2, 12 threads, and color-only materials, peak working set drops
  from 7.16 GB to 425 MB for `000001` exact and from 497 MB to 182 MB for
  `000002` exact, with byte-identical PNG output. The mode cannot be combined
  with `--lod auto`; multiple views rebuild the mesh per view.
- Texture sampling resolves the face texture once and inlines the sampler; UVs
  inside `0..1` skip the repeat path. A synthetic 16x16 microbenchmark measured
  1.7-2.7x higher nearest/bilinear sampling throughput.
- Multiple views render concurrently within the `--threads` budget when a full
  mesh is available. CLI and `serve` preserve request order, while each
  concurrent view owns its tile buffers.
- `serve` skips input reads and re-hashing when `input.hash` is present and the
  cache hits. `supervise` injects the hash it already computed for routing, so
  repeated inputs take the no-read cache path.
- `serve` and `supervise` add an estimated cache byte budget via
  `--cache-bytes`, defaulting to half of available memory. The oldest entries
  are evicted first; a single oversized entry is still allowed to remain, so
  two huge meshes do not stay resident together.
- Rasterizer tiles target about 1024 tiles: a 1024x1024 internal image uses
  32px tiles and a 2048x2048 image keeps 64px, instead of leaving 12 workers to
  finish 16-64 tiles in two straggling rounds. On `000001` (77.6M quads, 12
  threads) 256x256/ss1 drops from 5.7-6.4 s to 3.1-3.2 s, 512x512/ss1 from
  4.5-4.6 s to 3.1-3.2 s, 512x512/ss2 from 3.8 s to 3.2 s, and 1024x1024/ss1
  from 3.7 s to 3.2 s. RGBA stays identical and `tiles` no longer depends on
  the worker count.
- The rasterizer monomorphizes the triangle loop for textured and untextured
  geometry. The untextured path drops the per-pixel texture branch and UV
  interpolation; on `000001` (no textured triangles) the 1024x1024/ss2 render
  drops from 4.1 s to 3.9 s with identical output.
- Mesh page capacity now follows the median quads-per-non-air-block ratio of the
  last few pages with a 15% margin. Growth adds a quarter of the current
  capacity instead of doubling, and pages far below their reservation shrink at
  the end. `000001` mesh time drops from 4.0-4.3 s to 3.1-3.2 s and resident
  mesh from 10.7 GB to 7.9 GB; `000002` drops from 310 MB to 261 MB while its
  mesh pass stays at about 0.22 s.
- Release builds enable thin LTO and a single codegen unit. On the test host
  `000001` mesh and render are about 4-5% faster and `000002` parse is about 20%
  faster; release build time grows accordingly.
- `--lod auto` samples 128 evenly spaced pages before building a factor and
  only runs an exact count when the estimate is clearly above the budget. The
  count reuses the page cache and culling but allocates no vertices, ambient
  occlusion, or quads, so an oversized exact mesh is no longer built before
  falling back. On `000001` the auto mesh pass drops from 5.0-5.2 s to
  3.6-3.7 s with the same factor and output; a scene that fits, such as
  `000002`, pays about 30 ms for the sample.

## [0.2.0] - 2026-10-25

### Added

- macOS support for Apple Silicon (`aarch64-apple-darwin`) and Intel (`x86_64-apple-darwin`).
- macOS memory and capacity detection in CLI using `sysctl` and Mach VM statistics.
- Supervisor process RSS monitoring on macOS via `proc_pidinfo` for memory limit enforcement.
- `bench` peak RSS reporting on macOS via `getrusage`.
- CI test matrix and release distribution workflow expanded to include macOS runner and targets.
- Terminal image rendering for `render`: Kitty, iTerm2, Sixel, and half-block protocols via `--terminal`, with automatic protocol detection.

### Changed

- The CPU rasterizer clips each scanline to the triangle's row span, and streamed
  chunks now project and bin on the same worker pool that rasterizes them,
  chunking by projected quad count instead of page count. Render time on the
  large fixtures (1024x1024, supersample 2) drops from 271 ms to 147 ms
  (`DenseNonSolid`), 77 ms to 40 ms (`Atrium`), and 73 ms to 30 ms
  (`Valkyrie`). PNG output stays byte-identical; `pixelsTested` now reports the
  span fragments actually tested after row clipping.
- Parallel rendering now scales across SSAA downsampling, mesh page projection,
  LOD aggregation, and the parallel mesh builder, improving core utilization on
  large and flat scenes.
- Mesh memory use is reduced: `Vertex` shrinks from 36 to 16 bytes and `Quad`
  from 148 to 88 bytes (about 40% less geometry memory); `normal`, `color`,
  `texture`, `shade`, and `ao` move from the vertex to the quad. This is a
  public API change: code that constructs `Vertex` or reads those fields must
  read them from `Quad` instead.

### Fixed

- The supervisor samples worker RSS before enforcing the memory ceiling, so a
  worker is stopped in the same sampling cycle instead of one cycle later.

## [0.1.2] - 2026-10-25

### Fixed

- The MSI now sets `ALLUSERS=2` and `MSIINSTALLPERUSER=1`, so it uses the
  per-user context even when started from an elevated shell; files go to the
  user profile, the `PATH` entry belongs to the current user, and uninstall
  removes both.
- CI now runs an MSI install/uninstall smoke test covering the install
  directory, per-user registration, `PATH` entry, and file cleanup.

## [0.1.1] - 2026-10-25

### Added

- A per-user Windows MSI that installs to
  `%LOCALAPPDATA%\Programs\Blockscope`, appends the directory to the user
  `PATH`, removes both on uninstall, and supports
  `msiexec /i <msi> /qn` for unattended installs.
- CI builds the MSI on every push as a validation artifact; the release workflow
  uploads `blockscope-v<version>-x86_64-pc-windows-msvc.msi` and its `.sha256`
  for `v*` tags.

### Changed

- Windows installation docs now prefer the MSI and keep the portable zip as an
  alternative.

## [0.1.0] - 2026-10-25

First public snapshot of the current workspace version.

### Added

- `.litematic` v1-v7 parsing: metadata, regions, palettes, packed block states,
  block entities, entities, and pending ticks.
- Canonical Scene IR, material statistics, diagnostics, deterministic manifests,
  `inputHash`, and `sceneHash`.
- Built-in color catalog for common block families, partial shapes, fluids, and
  static block entities.
- Resource-pack materials: blockstates/models, parent chains, multipart, UVs,
  rotation, tint, cutout/translucent layers, PNG textures, and overlays.
- Chest body/lid/lock model and entity textures.
- Paged meshes, face culling, ambient occlusion, and OBJ/PLY export.
- CPU orthographic camera, tiled rasterization, `flat-v1` / `simple-ao-v1`
  lighting, supersampling 1-4, multi-view output, and PNG.
- Fixed LOD `2..=16` and `--lod auto` memory-budget degradation.
- `inspect`, `validate`, `stats`, `mesh`, `render`, `bench`, `materials`,
  `capacity`, `serve`, and `supervise` commands.
- Stdio newline-delimited JSON protocol v1, plus supervisor queues, timeouts,
  memory ceilings, and worker pools.
- Capacity detection, mesh/render limits, stable error codes, and a Docker image.
- Golden manifest/PNG, concurrency, protocol, and optional real-file tests.
- User-facing README, contributing guide, code of conduct, and this changelog.
- Chinese and English user documentation under `docs/user`.
- Bounded file reader: inputs must be regular files and are checked against the
  size limit before reading. Directories, FIFOs, devices, and oversized files are
  rejected.
- Regression tests for the thread cap, non-ASCII backgrounds, and protocol
  retryability.
- Split CLI command implementations into `crates/cli/src/commands/`.
- Split the streaming rasterizer into `crates/render/src/rasterizer/stream.rs`
  and `downsample.rs`.
- `.github/workflows/release.yml`: a `v*` tag is checked against the workspace
  version, the GitHub Release is created from `CHANGELOG.md`, and prebuilt
  Windows x86_64 and Linux x86_64/aarch64 binaries are uploaded with `.sha256`
  checksum files.

### Changed

- Renamed the project to `Blockscope` (previously `Litematic-image-render`) and
  positioned it as a general Litematic image-rendering engine; user
  documentation no longer assumes QQBot.
- Renamed the CLI package to `blockscope-cli` and the binary from `renderd` to
  `blockscope`.
- Renamed the design document to `blockscope-engineering-design.md` and marked it
  as historical.
- Worker/rasterizer threads for mesh, LOD, `serve`, and `supervise` are capped at
  256; oversized requests return `INVALID_RENDER_OPTIONS`.
- `supervise` returns `retryable: false` for `INVALID_REQUEST`, matching the
  protocol documentation.
- Supervisor routing hashes are computed in the dispatch loop instead of the
  stdin reader thread.
- Removed the unused `thiserror` dependency and the duplicate `flate2`
  dev-dependency.
- Aligned rendering parallelism, same-state culling, texture limits, and
  protocol error-code documentation.
- Marked the v1 engine protocol as implemented.
- The installation chapter now points at prebuilt binaries first and marks
  building from source as a development path.
- The README now links GitHub Releases and lists the supported architectures.
- Slimmed the root README to navigation, contribution, and license information.

### Fixed

- Fixed a panic when `Rgba::from_hex` received a multi-byte non-ASCII color.
- Fixed oversized `threads` requests creating excessive scoped threads and
  crashing a worker.
- Fixed `serve`, the CLI, and `supervise` reading entire files before parser
  limits were applied.
- Fixed `supervise` blocking its stdin reader on FIFOs, devices, or oversized
  files.
- Fixed `INVALID_REQUEST` being marked retryable by the supervisor.

### Security

- Default limits cover input size, decompressed size, regions, volume, meshes,
  pixels, and threads.
- Resource packs and Minecraft client assets are not distributed with the
  repository.
