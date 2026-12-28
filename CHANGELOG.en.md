# Changelog

[中文](CHANGELOG.md)

User-facing changes are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and versions follow
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- Render a single PNG in CPU bands with `--backend cpu --band-rows N` or opt in
  to experimental `--backend dda`. DDA preserves grazing hits and accounts for
  temporary index allocations until they are freed.

- Add `cargo xtask entity-sync` and a scheduled/manual CI workflow: obtain a
  client jar, enumerate the entity registry and baked model layers, report
  entity IDs that are not registered yet, and generate reviewable model
  configuration candidates (always `reviewed: false`, never overwriting
  existing registrations, never committing game assets). `cargo xtask
  entity-gallery` gains `--witnesses` so variants whose predicate cannot be
  synthesised still produce review samples instead of failing closed.
- Entity rendering consumes more saved state, each verified against the 26.2
  client bytecode: animals (wolf angry coat, collar tints, fox sleeping coat and
  `Crouching` pose, sheep wool palette and the 26.2 wool undercoat layer,
  trader-llama carpet), monsters and misc (snow-golem pumpkin default block
  state, wither `Invul` scale and invulnerable texture, iron-golem crackiness,
  ravager attack/stun/roar poses), humanoids (armor-stand `Invisible`, bogged
  `sheared`, evoker and illusioner casting pose, piglin admiring-item and
  charged-crossbow poses, mannequin hidden layers and arm poses, `FallFlying`
  head pitch), and invisible item frames (no frame body, item moved out 1/16).
- `cargo xtask entity-fixture-audit` now recognises the NBT keys consumed by
  the code-driven state modules (equipment, armor, saved poses) and reports
  only genuinely unconsumed keys as gaps.
- Add `cargo xtask entity-visual-report` to render private entity fixtures with
  version-matched jars, produce five-view HTML/JSON evidence with input, asset,
  and binary hashes, and compare decoded RGBA against a previous candidate.
  Pixel changes produce diff images; reports never grant visual approval.
- Add opt-in GPU queue timestamps, CPU stage timings and the complete-frame
  `residency_profile` benchmark for page residency sessions. Timing is disabled
  by default to preserve asynchronous window presentation.
- Add GPU surface presentation for page residency sessions, with GPU
  supersample resolve and opaque window composition; image capture keeps its
  explicit readback path. Add optional background RAM geometry preparation
  with bounded result delivery, cancellation and event-loop wakeups. The local
  debug window uses both paths to reduce display overhead and input-thread work.
- Parse the `.litematic` `Entities` list into the Scene IR: support the v1
  wrapper and v2+ direct formats, preserve id, position, rotation, motion, and
  raw NBT, normalize negative-size region positions to the min corner, and
  report real entity counts in `inspect`, `stats`, and manifests. Scene hashes
  now cover entity data.
- Add the `blockscope-entity` registry, model DSL, NBT variant predicates,
  exact part models, static pose, attachments, seven model kinds, and the
  `cargo xtask entity-coverage` gate.
- Add the entity material layer: texture slots, per-texture tints, the 16-color
  dye table, painting motives, billboards, and an IO-free `EntitySnapshot`.
  Missing textures fall back to neutral gray for known entities and magenta for
  unknown entities. Litematica excludes players when saving, so players are not
  part of the entity scope.
- Add the `blockscope-text` layer: `reference`/`space`/`bitmap`/`unihex` fonts,
  JSON text components, legacy `§` formatting, wrapping/alignment, shadow,
  bold, italic, underline, strikethrough, backgrounds, and an IO-free
  `TextSnapshot`.
- Add the `blockscope-item` layer: legacy `tag` and modern `components` item
  stacks, `minecraft:item_model` lookup, 1.20–1.21.3 `overrides`, 1.21.4+ model
  definitions, generated and cuboid geometry, display transforms, item tints,
  special model descriptors, and an IO-free `ItemSnapshot`. Add the
  `cargo xtask item-coverage` report.
- Add the `blockscope-entity-mesh` layer: parts box UV/pose, all seven model
  kinds, item/block/text attachments, real `text_display` text, camera-facing
  billboards, merged textures, entity page merging, and render bounds.
  `render`, `mesh`, `animate`, `bench`, and `serve` now include entity
  geometry.
- Add the first exact humanoid data and a local reflection audit tool: the
  standard `humanoid_adult`/`skeleton_adult` families, 26.1+ zombie wiring,
  conditional texture selectors for villager type/profession/level, and
  `cargo xtask entity-model-dump`. The tool uses only a local client jar and
  library directory; it never writes game code or assets into the repository.
- Add humanoid geometry from the 26.2 client jar's baked `ModelLayers`:
  zombie/husk/drowned/giant, skeleton/stray/bogged/parched/wither skeleton,
  villager/wandering trader/zombie villager, illagers/witch,
  piglin/piglin brute/zombified piglin, and wide/slim mannequin models. Add
  `cargo xtask entity-model-layer`, fix part-rotation signs, bake root
  scale/offset into the Y-up conversion, and correct the static zombie arm
  pose. Villager and zombie villager overlay layers are inflated slightly to
  avoid coplanar depth conflicts. Their variants select type, profession, and
  level texture layers from `VillagerData`; the level-0 badge slot stays
  optional. Add `cargo xtask entity-model-audit`, which normalizes baked layers
  and compares every part, box, UV, inflate, and mirror against the built-in
   families. The initial 50-family comparison passed its original checks;
   stricter checks now reject unsupported scale/UV cases instead of certifying them.
- Add exact animal and monster models: temperate/cold/warm cows, pigs, and
  chickens with babies; sheep with sheared, wool, and dye-tinted layers;
  seven horse coat variants plus babies; charged creeper; spider/cave spider
  emissive eyes; and enderman emissive eyes. All families are generated from
  the 26.2 baked `ModelLayers` and covered by the audit.
- Complete the 26.2 non-player entity inventory: 157/157 unique IDs, 161
  versioned records, 270 variants and 167 families. Add the remaining aquatic,
  land, small-animal, 26.x mob, projectile, vehicle, payload-cart and invisible
  entity models, plus exact leashed-knot geometry and variant selectors.
  This is 26.2 coverage; older target versions and visual acceptance remain open.
- Add an interactive GPU session behind `GpuFrameSession::new_interactive`
  (`blockscope-render` feature `gpu`): opaque and cutout quads are encoded
  once as 32-byte compact records grouped per 256x64x256 region and per face
  direction, drawn with frustum and face-group culling, and the frame stays
  on the GPU until read back. GPU time per pass is reported through timestamp
  queries (`gpuOpaqueUs`, `gpuTranslucentUs`, `gpuFrameUs`,
  `gpuTimeSource`). Scenes containing billboards are refused with
  `BILLBOARD_UNSUPPORTED` instead of rendering wrong.
- Add compact WBOIT translucency (`new_interactive_wboit`): translucent quads
  as 32-byte records in per-region arenas with the same culling, 2.9x fewer
  translucent bytes than the full-record baseline.
- Add a page-residency session on one shared arena (`PageResidencySession`):
  resident pages are addressed by slot with two vertex-buffer binds per
  frame, down from one bind per page.
- Add page-level occlusion culling: a 6-bit closed-face mask per page and a
  breadth-first traversal from the camera. It is correct and cheap but
  changes frame time only once pages, not regions, are the draw unit.
- Add `MeshBuildOptions::structured`: the mesh builder emits one
  `BlockInstance` per rendered block (position, canonical state id, visible
  model-quad indices, per-quad AO, page-quad range) and exposes the resolved
  `StateGeometry` per state. The quad stream is unchanged. Greedy merging
  and structured output cannot be combined (`INVALID_MESH_OPTIONS`).

### Changed

- Change the streamed opaque path's depth band count from 12 to 16 and the
  staging backlog wait threshold from 32 MiB to 128 MiB. Both defaults come
  from a 2-24 band and 32/64/128 MiB sweep; three alternating `000001` runs at
  720p in one measurement set move the median frame time from 189.9 ms to
  185.8 ms and the p95 from 217.1 ms to 204.3 ms, with byte-identical exported
  PNGs against the previous defaults. See
  `docs/depth-bands-sweep-results.md`. Both environment knobs stay as
  diagnostic switches.
- Assemble streamed RAM geometry directly in wgpu staging memory, removing an
  intermediate byte-array allocation/copy while retaining transfer/backlog
  bounds. Two complete `000001` runs at 720p on the same reference hardware
  reduce median frame time from 339-363 ms to 197-207 ms with identical upload
  traffic and byte-identical exported PNGs.
- Reuse resident compact opaque page commands while preserving geometry and draw
  order, invalidating on visible-range, binding or page-upload changes. Two
  complete `vss` runs on the GTX 1650 SUPER at 720p reduce median frame time
  from about 16.1 ms to 13.2-13.7 ms. See `docs/residency-framerate-results.md`.
- **Breaking (0.x):** `MeshPage` gains `instances: Vec<BlockInstance>` and
  `Mesh` gains `states: Vec<StateGeometry>` and `state_names: Vec<String>`.
  Code that builds these with a struct literal must add the fields; they are
  empty for the default build.
- **Breaking (0.x):** `MeshBuildOptions` gains `structured: bool`. Code
  that fills every field with a struct literal must set it; code using
  `..Default::default()` is unaffected. `RenderStatistics` gains
  `residentLayout`, `arenaCandidateBytes`, `stateCandidateBytes`,
  `pagesTotal`, `pagesFrustum`, `pagesOccluded`, `pagesDrawn`, and the four
  `gpu*Us` timing fields; all are `#[serde(default)]` so existing JSON
  still parses.
- `RenderErrorCode` gains `BillboardUnsupported`. The worker maps it to 422.
- Add `entity-version-check`, `entity-version-audit` and
  `xtask/data/version_verification.json`: every family used by 1.20.1 is
  explicitly marked `verified-match`, `verified-legacy`, `verified-renderer` or
  `explicit-gap`. The jar-free `entity-version-check` runs in `cargo xtask
  check` and fails on unknown, undocumented or over-budget entries.
  `entity-version-audit` reads the matrix and compares every layer-backed family
  against a real 1.20.1 jar; a self-hosted CI workflow template uses mounted
  jars. The current matrix covers 127 families: all verified, zero explicit gaps;
  `--require-complete` passes.
- Add per-family 1.20.1/1.21.11 layer comparison and 1.20.1 versioned geometry:
  generate humanoid/monster/animal/horse/sheep/raft legacy and 1.20.1 baby
  families from the locally remapped client jars, split the corresponding entity
  records, and add 1.21.11 records. The real 1.20.1 all-entity fixture drops from
  55 version-fallback IDs to 0 with zero missing textures; the 1.20.1 matrix is
  127/127. Visual acceptance, animation, shaders and block entities are outside
  this gate.

### Fixed

- `render --auto-policy cost` no longer checks the CPU model. Version 2 of
  `auto-decision` moves reference-machine estimates to `dda.reference` and
  no longer uses them to recommend a backend on your machine.
- Extend `BLOCKSCOPE_STREAM_TIMING` with material opening, snapshot, bounds and
  renderer-initialization timings, separating preparation from worker execution
  without changing default JSON or PNG output.
- Reuse CPU workers across streamed meshing and rendering with the same thread
  budget, reducing small-batch startup overhead while preserving draw order,
  cancellation and memory windows; empty work does not start threads.
- Reuse the rounded camera origin in exact CPU vertex packing and translucent
  replay, preserving pixels without adding per-pixel or per-triangle caches.
- Reject ordinary backfaces before decoding vertices in CPU projection and GPU
  translucent preparation, preserving billboard orientation, degenerate fallbacks,
  transparency precision and culling statistics.
- Restore bounded mesh streaming for large scenes with overhanging base models
  such as signs and banners, avoiding full-mesh time and memory regressions.
  CLI and service streaming preserve framing; supplemental-content restrictions remain.
- Preserve later lines on legacy signs without a Text1 field in auto, CPU and banded PNG output.
- Preserve side-on DDA hits along voxel boundaries and avoid rounding
  reversible translucent edges onto pixel centers in exact CPU mode.
- Stabilize depth tests on coplanar axis-aligned surfaces in CPU and DDA.
  The chest body and lid now resolve in submission order where they overlap.
  Both backends retain their own translucent sorting rules.

- Render pillager crossbows with third-person hand transforms, saved equipment
  and handedness, including loaded arrow/firework models. Correct item display
  rotation/scale/translation order and report missing attachment item models.
- Restore independent pillager arms instead of using the transparent crossed-arm
  region. Select neutral or crossbow-hold poses from legacy/modern equipment and
  follow head pitch. Preserve illager model pixels for exact UVs, apply renderer
  scale separately, and hide the hat except for illusioners. Correct the shared
  box top/bottom UV regions after converting to Y-up coordinates.
- Correct regular standing/wall sign geometry, orientation and legacy atlas UVs.
  Render front/back and legacy text, dye colors, glowing outlines and clipped
  lines. Retain block-entity NBT by default; the explicit ignore flag omits text.
  CLI rendering falls back from mesh streaming for sign text; explicit service
  streams reject it. Hanging signs remain outside this slice.
- Fix missing or duplicate supervisor results during shutdown, including pending
  input hashes, idle worker exits and stdout reader races. Reject overflowing
  memory and timeout options before starting workers.
- Reject duplicate parsed view angles in `render` and `serve` so one request
  cannot overwrite its own output files.

- Validate `MeshBuildOptions` in `PageMesher::new`: `greedy + structured` now
  returns `INVALID_MESH_OPTIONS` instead of instances with an empty quad range.
- Compose item-model `transformation` in vanilla's `T * L * R * S` order.
- Align text `center`/`right` against the widest line instead of the wrap width.
- Use vanilla's box-unwrap UV direction for entity up faces.
- Bound the camera-centre offset for f32 precision, not just the scene span, so
  a far `camera_target` falls back to the CPU path.
- Reject multi-view sessions whose views cannot share the encoded buffer
  (different frame origin or lighting) instead of rendering misaligned geometry.
- Bound every ffmpeg wait, kill an encoder that stops reading, and only sweep
  temporary outputs older than an hour.
- Reject unknown `xtask` options and honour `--flag=false`, so the coverage gates
  cannot pass vacuously; compile the entity-model dumper in a private per-run
  temporary directory.
- Fix a panic in one multi-view render aborting the whole `serve` process: the
  view now only fails its own batch with `INTERNAL_ERROR`.
- Fix the supervisor's worker handshake and reaping stalling the event loop: the
  `hello` wait now has a 30 second deadline and a worker that closed stdout is
  killed before it is reaped. In-flight jobs are no longer dropped on shutdown;
  every one is answered with `SHUTDOWN`. `format` is now classified
  case-insensitively like the worker accepts it, so `"MP4"` no longer gets the
  image deadline.
- Fix item quads sampling the merged atlas without the `item_offset`, so dropped
  items, item frames, item attachments and item displays used the wrong texture
  whenever block or entity textures were present.
- Fix the state-instanced layout reading the first region's side table in every
  region after the first, so both the visibility mask and ambient occlusion were
  wrong: the per-region vertex buffers are now created after the side offsets
  are rebased. Adds a byte-parity test across two region keys.
- Restore glass, water, ice, and other translucent blocks in page-resident
  interactive previews through WBOIT. Both layers share the residency budget
  and survive eviction and host-cache revisits. A page that cannot fit remains
  missing in full instead of displaying only its opaque layer.
- Preserve undeformed entity-box UV dimensions when using positive or negative
  inflate, and retain valid zero-thickness faces. Add saved negative `Age` baby
  selection for the registered animal families.
- Restore builtin catalog loading with the referenced monster rest-geometry
  families; preserve ghast/elder unwrap dimensions through renderer scale and
  support slot-specific texture atlas sizes for Breeze. Boat/raft, ordinary
  minecarts and payload minecarts are integrated; visual acceptance remains open.
- Reject extra audit parts/slots, unsupported part/UV scales, family translations
  and mismatched overlay transforms; match boxes one-to-one within tolerance.
- Register dropped items and render ground-context models with deterministic
  quantity stacks. Empty saved stacks are not repaired into fake items; unsupported
  special-item geometry stays diagnosed. Verified with 26.2 apple/stone textures;
  complete version and visual acceptance remain pending.
- Make `--force-limits` raise the entity-mesh quad and vertex budget as well as
  block-mesh limits. A 96-region, 196,147-item dropped-item fixture now renders
  5.5 million triangles instead of failing at the default entity cap.
- Support saved default block states, `DisplayOffset` and vanilla block-display
  transform order for minecart payloads; add TNT, glow item frames, fishing
  bobbers and empty geometry for invisible entities. Add inclusive numeric
  `gte` predicates, fixing clamped pufferfish states.
- Match texture-selector cases with or without the `minecraft:` prefix, fixing
  cat/wolf variants and llama carpet equipment; add selector bit masks/shifts
  for packed horse colors, and accept both `Facing`/`facing` on paintings.
- Support the legacy 1.20-1.21.1 entity IDs: generic boat/chest-boat with
  `Type` wood selection and distinct bamboo raft geometry, the legacy potion
  projectile, display entities back to 1.20, and painting `variant`/legacy
  `Motive` fields. Add an opt-in 124-region, 198,556-entity 1.20.1 fixture test
  that renders more than 13 million triangles.
- Add `cargo xtask entity-fixture-audit`, which resolves real litematic NBT and
  reports unknown entities, version/variant fallbacks, uncovered selector values
  and model-unconsumed NBT keys. The 1.20.1 all-entity fixture initially reported
  124 IDs and 55 version fallback IDs with zero uncovered selector values; the
  later per-family 1.20.1 comparison drops the version fallbacks to zero.
- Add the first typed `EntityState` slice. Experience orbs now select the
  vanilla 16px sprite from `Value`, use the 0.3 renderer scale and vertical
  center, and resolve the legacy or 26.2 texture path by version. Saved
  interaction `width`/`height` override the registry 0x0 hitbox with vanilla's
  1x1 defaults.
- Render the snow golem's saved `Pumpkin` as the vanilla carved-pumpkin head
  layer: head part transform, 0.34375-block lift, 180-degree Y rotation and
  0.625 scale. Numeric attachment sources now fall back to the declared default
  block state instead of being rejected as malformed block NBT.
- Furnace minecarts now derive the furnace `lit` display state from saved
  `Fuel`, and block-state collection includes the lit model before meshing.
- Add whole-model texture overlays and wire the 1.20.1 horse markings from the
  high byte of packed `Variant`: white, whitefield, whitedots and blackdots,
  with separate baby marking textures. Optional selectors with no default are
  no longer reported as uncovered audit gaps.
- Rebuild the shulker model from the 26.2 baked layer (`y_up = 24 - y_down`) and
  animate the saved `Peek` byte with vanilla's lid pivot lift and PI/8 lid
  twist. `AttachFace` applies the 26.2 opposite-face quaternion around the
  block-center hinge.
- Capture the remaining observed NBT state in typed form: area-effect-cloud
  color/duration/particle/radius, evoker-fangs warmup, firework `ShotAtAngle`
  and dropped-item `Age`. These are dynamic, particle or camera-relative
  values, not standalone static geometry. The 1.20.1 fixture audit now reports
  zero unhandled NBT keys.
- Add a versioned entity texture alias table and `entity-fixture-audit --jar`
  texture verification. The 1.20.1, 1.21.11 and 26.2 client jars report zero
  missing entity textures for the 1.20.1 fixture after applying their version
  paths. Material cache keys now include the data version.
- Make the local model dumper accept older `PartPose` classes without
  `xScale`/`yScale`/`zScale`. Locally remapped 1.20.1 and 1.21.11 client jars
  now dump `ModelLayers.SHULKER`, and both geometries match the 26.2 layer.
- Treat 26.1, 26.2 and 26.3 as one entity contract: extend 26.2-only records
  down to data version 4786 and 26.2-bounded records through 5023. Add a
  regression test that all 26.2 non-player IDs resolve without version fallback
  and identically at 4786, 4903 and 5023. Split the legacy XP-orb and phantom
  records just before 26.1.

- Accept SlopeCraft 5.x `.litematic` files whose `BlockStates` array is longer
  than the packed word count when the extra longs are zero padding; truncate the
  padding and emit a `BLOCK_STATE_PADDING_IGNORED` warning. Raise the default
  decompressed NBT limit to 512 MiB.
- `--force-limits` now raises the NBT tag limit to 100,000,000 so entity-heavy
  stress fixtures can be loaded.

### Known issues

- The 2026-12-07 entity projection pass found that the snow golem `Pumpkin`
  block attachment omits `facing`. The 1.20.1 `minecraft:carved_pumpkin`
  blockstate only defines `facing=` variants, so model resolution fails and
  falls back to a colour block (`missing models 1`). Planned fix:
  `minecraft:carved_pumpkin[facing=north]` plus a test pack using the real
  facing variants. Sign text and typed sign geometry are still part of the
  pending `block-entity-details` work, so `sign_test` currently only exercises
  fallback board geometry.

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
