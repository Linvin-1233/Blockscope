# 3D Interactive Engine Feasibility

**Status:** research v3 after the 2026-11-15 scope decisions. No implementation.
Branch `research/3d-movable-rendering`.

**Question:** can Blockscope expose a headless interactive 3D rendering engine
with the complete scene pipeline (block and entity mesh, material snapshot,
texture atlas, cutout/translucent layers), callable by an independent upstream
service, at a caller-selected window size, targeting at least 60 fps for normal
scenes without LOD?

## Verdict

The **engine and API shape is feasible**. Blockscope already builds the complete
mesh and atlas, and `GpuFrameSession` already keeps opaque/cutout geometry
resident across camera moves. A headless engine needs no window, which removes
the largest platform dependency.

The **60 fps target is feasible for normal scenes** on a mid-range GPU once the
frame path stops reading pixels back and stops projecting translucency on the
CPU. It is not a universal guarantee for the `000001`/`000002` stress cubes or
for scenes that exceed the configured memory/thread budget. Those cases are
excluded from the 60 fps requirement and may return a lower frame rate with
diagnostics.

No LOD is used. Performance work reduces the number of submitted vertices and
triangles through visibility culling, not through geometric simplification. The
reference GTX 1650 SUPER sustains roughly 300 million visible triangles per
second in this pipeline, which is about 5 million triangles per 60 fps frame.
Normal builds must fit that visible-triangle budget; the stress cubes do not.

## Direct Answers

| Question | Answer |
| --- | --- |
| Can the existing `Mesh` be handed to the GPU backend directly? | Yes for opaque/cutout geometry: `GpuFrameSession` accepts `&Mesh` and `instance::encode_page` converts every opaque/cutout quad to a 92-byte `GpuQuad`. Translucent quads are currently extracted and CPU-projected separately; they are not direct instances. Billboards are also not oriented by `GpuFrameSession`, so a mesh containing them is rendered incorrectly unless the shader is extended or the scene is rejected. |
| Does the GPU backend handle Blockscope materials correctly? | Yes for the current static material model: the shelf-packed RGBA8 atlas, texture ids, tint, per-quad color, AO, shade, cutout alpha, and translucent layer are all encoded and sampled in WGSL. Textures use the same wrap and half-texel rules as the CPU path. Caveats: animated textures use only the first frame, the atlas is capped at 8192 pixels per side, decoded textures are capped at 256 MiB, and GPU output is visually close but not byte-identical (measured max channel delta 1, 2.7-11.3% differing pixels on the reference D3D12 host). |
| Is independent-process invocation feasible? | Yes, but frame transport is the hard part. The renderer can run in a subprocess and the control plane can stay NDJSON. Raw RGBA at 1080p60 is about 500 MB/s and at 4K60 about 2 GB/s, so stdio/PNG/base64 cannot carry it. Use a shared-memory ring for local 1080p, an encoded H.264/HEVC stream for 4K or remote callers, or a shared GPU texture for same-machine zero-copy. |
| How do large scenes behave in VRAM and frame rate? | `000002` color (2.30M quads) needs 201.9 MB resident and measures 17-22 ms/frame at 720p-1080p including readback. The 10.7M-quad scene needs about 927 MB and measures 55-83 ms. `000002` textured (39.84M quads) needs 3.66 GB of instances and fails the 1.29 GB budget on the 4 GB card; an 8 GB card fits it, but full-resident draw is roughly 5-15 fps before culling. `000001` textured is 128.63M triangles and 11.3 GB of host mesh; it is not a 4 GB or 8 GB resident case. |
| Is there enough benefit to continue? | Yes for a bounded normal-scene engine, conditional on a short spike. The hard parts (complete mesh, materials, atlas, instanced opaque/cutout, resident camera loop) already exist. The missing work is focused: no-readback frame path, instanced WBOIT, page culling, camera contract, and process transport. It is not worth promising universal 60 fps for the stress cubes or 4 GB cards without LOD. |

## Decisions Incorporated

- **No LOD.** All detail is preserved.
- **No built-in preview.** The target is an engine/API for an independent
  upstream caller. No `winit`, no embedded viewport, no UI.
- **60 fps for normal scenes.** The `000001`/`000002` stress cubes are explicitly
  out of the 60 fps requirement.
- **Caller-selected window size.** The request width and height are variable and
  may change between frames or sessions.
- **Independent upstream.** The caller is a separate process or service that
  Blockscope does not control. Frame delivery must cross a process boundary.
- **Over-budget behavior.** If a scene exceeds memory or thread settings, the
  engine reports the limitation. Extremely large scenes may run below 60 fps.
- **Static animated textures are acceptable.** Water, lava, and other animated
  textures may use the first frame in v1.
- **Delivery is a subcommand plus `serve` external calls.** No separate viewer
  binary is required.

## What Already Exists

| Capability | Location | Reuse |
| --- | --- | --- |
| Litematic parse, scene IR | `crates/litematic`, `crates/scene` | Direct |
| Block/entity mesh, pages | `crates/mesh`, `crates/entity-mesh` | Direct |
| Material snapshot and textures | `crates/material` | Direct |
| Shelf-packed GPU atlas | `crates/render/src/rasterizer/gpu/atlas.rs` | Direct |
| Instanced opaque/cutout draws | `crates/render/src/rasterizer/gpu/instance.rs` | Direct |
| Camera-relative GPU transform | `crates/render/src/camera.rs` | Extend for caller camera |
| Resident mesh frame loop | `crates/render/src/rasterizer/gpu/frame.rs` | Extend for no-readback output |
| WBOIT targets and composite | `crates/render/src/rasterizer/gpu/translucent.rs` | Reuse for an instanced pass |
| Page-chunk mesh streaming | `crates/mesh/src/builder/stream.rs` | Foundation for page residency |
| Prepared block + entity scene | `crates/cli/src/runtime.rs` (`PreparedScene`) | Extract to a shared library |
| stdio service protocol | `crates/cli/src/serve.rs` | Add session/frame messages |

The existing `GpuFrameSession` is the closest primitive:

```text
new(scene, mesh, options, textures)
  -> upload every opaque/cutout quad once (GpuQuad, 92 bytes)
  -> cache the atlas
render_frame(camera)
  -> rewrite camera uniform
  -> project and sort translucent quads on the CPU
  -> draw opaque/cutout
  -> draw translucent / WBOIT
  -> read back and resolve to RGBA
```

An engine needs the same session with three changes: output to a reusable GPU
texture instead of a readback, a camera contract controlled by the caller, and
an instanced translucent path that does not serialize the CPU. The frame must
then cross the process boundary to the independent upstream.

## Measured Evidence

Environment: Windows 11, Ryzen 5 5500 (6C/12T), 47.9 GB RAM, NVIDIA GTX 1650
SUPER 4 GB, D3D12, release build, 26.2-Fabric.jar, 12 mesh threads. This is a
2019 entry-level GPU; current mid-range and high-end cards are materially
faster. The numbers establish order of magnitude, not a product promise.

Commands:

```powershell
cargo build --release -p blockscope-cli --features gpu `
  --example frame_session_bench --example frame_session_texture_bench

.\target\release\examples\frame_session_bench.exe `
  fixtures\private\000002.litematic 1280 720 12

.\target\release\examples\frame_session_texture_bench.exe `
  fixtures\private\000002.litematic `
  fixtures\private\texture\26.2-Fabric.jar 1280 720
```

### Resident session measurements

Frame times include the current session's readback and resolve. `draw_us` only
measures CPU command submission; GPU execution is hidden inside the readback
wait. These totals are conservative upper bounds for an engine frame path.

| Scene | Mesh | Pages | Resident | Frame cost | Readback | Notes |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| `000002` color, 720p | 2.30M quads | 13,824 | 201.9 MB | 16.95 ms | 14.1 ms | 1,846 translucent quads |
| `000002` color, 1080p | 2.30M quads | 13,824 | 201.9 MB | 21.8 ms | 16.9 ms | readback dominates |
| `2w...` color, 720p | 10.66M quads | 20,769 | 926.8 MB | 68-70 ms | 37-52 ms | 100,622 translucent quads; project 19-21 ms |
| `2w...` color, 1080p | 10.66M quads | 20,769 | 926.8 MB | 70-83 ms | 37-52 ms | geometry-bound, not fill-bound |
| `2w...` textured, 720p | 10.72M quads | 20,769 | 931.2 MB | 54.8 ms | included | mesh 424 ms, setup 1.08 s |
| `2w...` textured, 1080p | 10.72M quads | 20,769 | 931.2 MB | 56.0 ms | included | nearly resolution-independent |
| `000002` textured, 128p | 39.84M quads | 13,824 | 3.66 GB required | fails | n/a | 1.29 GB budget on 4 GB |
| `000001` textured | 128.63M triangles | 2,744 | 11.3 GB host mesh | not measured | n/a | not viable as a resident table |

`000002` and `000001` are not representative buildings: they are solid
`370^3` and `211^3` material stress cubes. `2w...` is a `2050 x 2 x 2562` flat
terrain stress scene. Real builds are usually hollow and surface-dominated, so
visible triangle count matters far more than block count.

### Triangle budget

The 10.72M-quad scene renders in about 36 ms of GPU work at 1080p once the
readback copy is discounted. That is roughly 300 million triangles per second
on the reference card, including shading and depth. A 60 fps frame therefore has
a budget of about 5 million visible triangles.

| Scene | Reported triangles | 60 fps budget multiple | 80% culled | Result at 300M tri/s |
| --- | ---: | ---: | ---: | --- |
| `000002` textured | 39.8M | 8.0x | 8.0M | ~37 fps |
| `000001` textured | 128.6M | 25.7x | 25.7M | ~12 fps |
| A 5M-triangle build | 5.0M | 1.0x | 1.0M | 60 fps |

The 80% figure is illustrative. Frustum culling may remove more or less
depending on the camera, and a solid stress cube needs a page-level enclosure
flag to avoid drawing interior pages. The conclusion is stable: without LOD,
the engine hits 60 fps when the *visible* triangle count fits the GPU's measured
budget. That budget differs by GPU, resolution, and shading cost.

At 4K the pixel count is 8.3M, four times 1080p. The measured scenes are
geometry-bound, so 4K adds fill cost but does not reduce the triangle problem.
The `000001`/`000002` stress cases are excluded from the 60 fps target, but a
normal scene with 5M visible triangles still has to be measured at the requested
window size before a 60 fps claim is made.

### Avoidable costs

- **Readback and resolve.** At 2.3M quads readback is most of the frame. An
  engine frame should stay on the GPU; only an explicit screenshot or CPU
  export should read back.
- **CPU translucent projection.** The 100k-quad translucent layer costs 19-21 ms
  per frame before GPU work. WBOIT is order-independent, so the same `GpuQuad`
  instances can be drawn unsorted into the accumulation/reveal targets. This
  removes the CPU projection and sort from the frame path.
- **Interior pages.** A full resident stress cube uploads and vertex-shades
  geometry that is never visible. Page-level enclosure/frustum culling is the
  highest-leverage no-LOD optimization.
- **Per-batch submits.** The current session creates and submits one command
  encoder per batch. An engine should record all page/group draws into one
  encoder per frame and submit once.

### VRAM admission caveat

`crates/render/src/rasterizer/gpu/budget.rs` uses 60 percent of adapter VRAM,
but only Linux probes the real value. Windows and macOS fall back to a 2 GiB
discrete floor, so a 4 GB or 8 GB card is treated as having a 1.29 GB working
set unless `BLOCKSCOPE_GPU_VRAM_BYTES` is set. An engine that admits large
resident tables must add a real Windows/macOS probe or expose an explicit
budget setting.

## Feasibility by Scene Class

This table is a planning estimate, not a benchmark. "Culled" means page-level
enclosure plus frustum plus backface-group culling. No LOD is used.

| Class | Visible triangles | 4 GB reference | 8-12 GB mid-range | Requirement |
| --- | ---: | --- | --- | --- |
| Typical build | < 5M | 60 fps | 60 fps | Targets 60 fps |
| Detailed surface | 5-15M | 30-60 fps | 60 fps | Targets 60 fps where possible |
| `000002` stress cube | 8-10M after culling | 30-37 fps | 60 fps | Excluded from 60 fps |
| `000001` stress cube | 25M+ after culling | 12 fps | 20-30 fps | Excluded from 60 fps |
| Over memory/thread budget | n/a | best effort | best effort | May run below 60 fps |

The engine should expose the measured visible-triangle count and predicted frame
time. The upstream decides whether to accept the frame rate, lower the requested
window size, or reject the scene.

## Sodium Reference

Sodium is a high-value architectural reference, but it is **not a code source**.
The current repository license is [Polyform Shield 1.0.0](https://github.com/CaffeineMC/sodium/blob/dev/LICENSE.md),
not a permissive license. Study the behavior and reimplement independently.
Do not copy Sodium source into Blockscope.

Sodium 0.6/0.9 dev layout:

- 16x16x16 sections are grouped into `8 x 4 x 8` regions (128 x 64 x 128
  blocks). Each region owns arena-backed geometry/index buffers.
- Each region builds a `MultiDrawBatch`; the renderer emits one draw per region
  per render pass instead of one draw per section.
- Section geometry is grouped by face direction (positive/negative X/Y/Z plus
  unassigned). `getVisibleFaces` uses the camera position relative to the
  section to skip groups that face away from the viewer.
- Occlusion culling is a BFS over the section graph with directional visibility
  encoding, not just a frustum test. It can reject interior sections that are
  hidden by opaque geometry. Sodium 0.9 adds asynchronous culling.
- Translucent geometry is sorted per section. Render regions are sorted
  back-to-front; within a section, Sodium uses static/dynamic BSP or topological
  sorting and a per-section index buffer. It does **not** use WBOIT.
- Mesh building, culling, and upload are job-based; the render thread consumes
  completed results.

Mapping to Blockscope:

| Sodium | Blockscope equivalent | Notes |
| --- | --- | --- |
| 16^3 section | `MeshPage` 16^3 | Existing page size already matches |
| 8x4x8 region | Page region, size to be tuned | One region buffer and draw range |
| Region multi-draw | Per-region draw range / multi-draw | wgpu feature support varies; fallback to one draw per region |
| Face-direction groups | `QuadNormal` / `GpuQuad` normal code | Split resident buffers into 7 groups; mask by `dot(normal, camera_forward)` for orthographic, not by Sodium's camera-position test |
| BFS occlusion | Page visibility bitmask + page graph BFS | Directly addresses solid stress cubes and interior pages |
| Per-section translucent sort | Per-page sorted index buffer | Quality-preserving alternative to WBOIT |
| Async build/upload | `build_mesh_streaming` + upload queue | Static scene makes the lifecycle simpler |

What transfers well:

1. **Region grouping and face-direction groups.** These reduce draw calls and
   vertex work without changing geometry or visual detail. They fit the no-LOD
   decision and should be part of step 3.
2. **Occlusion BFS.** A page-level visibility graph is the strongest no-LOD
   answer to the stress-cube problem. It is more valuable than plain frustum
   culling and should be evaluated before page residency.
3. **Per-page translucent sorting.** This avoids WBOIT's approximation. Sodium's
   BSP/topo approach is complex, but Blockscope's scene is static, so a simpler
   per-page sort may be enough. This should be evaluated before committing to
   WBOIT in step 4.
4. **Async build/upload.** Blockscope already has page-chunk mesh building; the
   missing piece is a bounded upload queue and page lifetime management.

What does not transfer directly:

- Sodium uses OpenGL 4.5 multi-draw. wgpu exposes multi-draw through optional
  features and backend support varies. Design a per-region draw fallback. For
  Blockscope's page counts, one draw per region is already a large reduction:
  `370^3` blocks is 54 `8x4x8` regions and `211^3` is 16 regions.
- Sodium's `getVisibleFaces` uses the camera position relative to the section
  because Minecraft uses a perspective camera. Blockscope's orthographic camera
  must use the camera forward vector (the existing `dot(normal, forward)` rule)
  instead. Do not port the position test blindly.
- Sodium's dynamic world/chunk lifecycle is much larger than a static
  `.litematic` scene. Blockscope does not need chunk loading, block updates, or
  entity streaming in the first engine.
- Sodium's translucent BSP sorter is tuned for Minecraft's section sizes and
  update patterns. Start with a simpler per-page sort and measure before
  adopting BSP.
- Sodium's license prevents code reuse.

References:

- Repository: <https://github.com/CaffeineMC/sodium>
- `OcclusionCuller.java`, `RenderRegion.java`, `DefaultChunkRenderer.java`,
  `TranslucentGeometryCollector.java` under
  `common/src/main/java/net/caffeinemc/mods/sodium/client/render/chunk/`.

## Camera Design

Camera choices have two independent axes plus an API choice:

- **Projection:** orthographic or perspective.
- **Control model:** orbit around a target, or free camera at an arbitrary
  position/orientation.
- **API model:** structured camera parameters, or a raw view/projection matrix.

Orbit vs free does not change GPU cost much; both produce a view matrix and a
frustum. The projection choice affects the shader path, depth handling, texture
interpolation, and visual character. The API choice affects how much of the
camera the upstream must own.

| Design | Depth and readability | Renderer cost | Best for | Drawbacks |
| --- | --- | --- | --- | --- |
| **Orthographic orbit** | No convergence; parallel lines stay parallel; best for alignment, symmetry, redstone, dimensions | Lowest; current camera math, linear depth, existing translucent path | Schematic/technical viewer; default Blockscope look | Flat depth cues; less immersive; inside/outside ambiguity |
| **Orthographic free/pan** | Same as orbit, but target moves freely | Same renderer; camera target/pan changes | Large builds, map-like navigation | No orbit around a point; easy to lose framing |
| **Perspective orbit** | Natural depth cues; more immersive and presentation-friendly | Medium; needs perspective projection, near/far, perspective-correct UV/depth, instanced WBOIT is the clean path | General-purpose 3D viewer; showcase/preview | Perspective distortion; harder alignment checks; z-precision and clipping work |
| **Perspective free-fly** | Most immersive; can enter interiors | Same perspective path; upstream owns navigation | Exploration, walkthroughs, interior inspection | Harder to frame a whole build; disorientation; more visible occlusion/translucency issues |
| **Raw view/projection matrix** | Whatever the upstream implements | Same renderer; engine derives basis/frustum | Advanced upstream with its own camera system | Upstream must get conventions right; no automatic fit; harder to debug |

### What each choice buys

- **Orthographic** keeps blocks visually aligned and makes zoom predictable.
  A wall at 100 blocks looks the same size as a wall at 5 blocks, which is good
  for technical inspection but bad for depth perception. It reuses the current
  shader, linear depth, and translucent ordering, so it is the cheapest and
  lowest-risk first camera.
- **Perspective** gives distance cues and a natural 3D feel. It is better for
  showcasing a build and for free navigation. It costs a new projection path:
  perspective-correct UVs and depth, near/far selection, and a translucent path
  that does not assume screen-space affine interpolation. The instanced WBOIT
  path is a good prerequisite because it keeps geometry in clip space.
- **Orbit** keeps a target centered and makes framing a structure easy. It is
  the right default for a preview engine.
- **Free-fly** lets the caller move through the build, but the upstream must own
  navigation, collision/ground policy, and framing. The engine only needs a
  camera position/orientation. This is best exposed as a camera mode, not as
  built-in controls.
- **Raw matrices** maximize flexibility for an independent upstream. The engine
  can still derive the camera basis for billboards and frustum planes for
  culling. The cost is that the upstream must understand handedness, up axis,
  depth range, and projection conventions. A structured camera with an optional
  matrix escape hatch is easier to support.

### Recommendation

Because the upstream is independent, Blockscope should **not own camera input or
UI**. Expose a serializable camera contract and let the upstream drive it:

```text
CameraSpec
  projection: orthographic | perspective
  mode: orbit | free
  orbit: target, yaw, elevation, scale (ortho) or distance/fov (perspective)
  free: eye, forward, up, fov (perspective)
  optional: raw view/projection matrix
```

Recommended order:

1. **MVP: orthographic orbit.** Reuses the current renderer, matches the
   schematic look, and is the lowest-risk path to 60 fps. Add pan/zoom and a
   stable frame origin.
2. **Phase 2: perspective orbit.** Add it after instanced WBOIT and page
   culling, because perspective changes the translucent and depth paths. This is
   the best general-purpose mode if the upstream wants a natural 3D view.
3. **Free camera.** Once perspective exists, a free camera is mostly a
   different set of camera parameters. The upstream owns navigation.
4. **Raw matrix.** Add as an advanced escape hatch after the structured camera
   contract is stable. Document conventions and validate the matrix.

If only one projection can ship first, choose **orthographic orbit** for a
schematic engine and **perspective orbit** for a general presentation engine.
Do not force the upstream into a specific control model; expose the camera and
the scene bounds, plus an optional fit helper.

### Window size and aspect

The request width and height are variable. Define the behavior explicitly:

- Orthographic: `scale` is pixels per block. On resize, keep the scale and show
  more or less of the scene, or refit; the caller chooses. This keeps block
  sizes stable.
- Perspective: fix vertical FOV and derive horizontal FOV from aspect, so a
  wider window shows more horizontally without changing vertical framing.
- Provide a fit helper that uses the scene bounds, padding, and aspect ratio.
- Recreate GPU targets when the requested size changes; pool by size to avoid
  churn. Enforce `max_texture_dimension_2d` and a pixel budget.
- Do not tie internal render size to the output size unless the caller requests
  dynamic scaling. Dynamic scaling helps fill-bound scenes, not triangle-bound
  scenes.

## Implementation Order and Gates

The order below is agreed. Each step has a gate; do not start the next step until
the current gate passes. This keeps the experiment isolated from the offline
renderer and prevents a large integration from hiding a failed assumption.

| Order | Work | Verification gate |
| ---: | --- | --- |
| 1 | Fix VRAM budget correctness | An 8 GB adapter reports an 8 GB class budget on Windows/macOS; the override still wins; CPU goldens and offline GPU output are unchanged. |
| 2 | No-readback frame path | A reusable GPU texture is the frame output; per-frame readback is gone; GPU time comes from timestamp queries, not wall-clock minus readback. |
| 3 | Page partition, region grouping, face groups, frustum culling | Each page has an AABB and a draw range; visible pages are culled on the CPU; face-direction groups skip back-facing geometry; a culling-on render matches a culling-off render at the same camera. |
| 3b | Page visibility BFS | Sodium-style occlusion traversal over the page graph; interior pages are skipped; a BFS-on render matches a BFS-off render outside hidden geometry. |
| 4 | Translucency strategy | Evaluate Sodium-style per-page sorted translucency first; only fall back to instanced WBOIT if the visual acceptance gate passes. Offline defaults are unchanged. |
| 5 | Independent-process transport | A local client receives latest-only frames through the chosen transport; delivered FPS and latency are measured at the requested sizes. |

Important dependency notes:

- **Step 3 does not reduce VRAM.** It reduces submitted draws and triangles.
  Full residency still scales with total scene size. Page residency is a
  separate step after the page draw ranges exist. If VRAM is the primary
  constraint, insert `page-residency` between 3 and 4; do not pretend frustum
  culling solves memory.
- **Frustum culling may be insufficient.** Sodium's occlusion BFS is the
  reference for the next increment: build a page visibility bitmask and traverse
  the page graph from the camera page. Add this before page residency if the
  visible-page ratio is still too high. The page enclosure flag is a cheap
  subset of the same idea.
- **Step 2 needs a GPU timer.** Without readback, wall-clock time is not GPU
  time. Add `TIMESTAMP_QUERY` when the adapter supports it, or use a
  `queue.on_submitted_work_done` fence for a conservative measurement. Record
  the method in the benchmark output.
- **Step 4 is a strategy decision, not automatically WBOIT.** WBOIT is
  order-independent but approximate. The existing offline GPU WBOIT path already
  differs from the CPU reference by 2.7-11.3% of pixels with a maximum channel
  delta of 1 on the reference host. Sodium's per-section sorted index buffer is
  the quality-preserving reference. Evaluate it on representative translucent
  scenes first; use WBOIT only if the acceptance gate passes, and keep it behind
  the interactive feature.
- **Step 5 is the only step that affects integration latency.** Raw RGBA at
  1080p60 is about 500 MB/s and at 4K60 about 2 GB/s. Do not benchmark the
  renderer and call it end-to-end latency.
- **Isolation rule.** Put the interactive session, camera, culling, WBOIT, and
  transport in a new crate or feature. Do not change default `render`,
  `animate`, `serve`, CPU goldens, or the existing GPU backend selection. The
  VRAM budget fix is the one shared correctness change; gate it with tests and
  keep its behavior identical except for the corrected budget.

## Required Work

| Work item | Why | Size | Risk |
| --- | --- | --- | --- |
| Engine library crate | Share scene preparation and session lifecycle with CLI/serve | M | Refactor without changing CLI behavior |
| Camera contract | Caller controls projection and view; no input/UI in engine | S-M | Orthographic vs perspective, conventions |
| No-readback frame path | Keep the frame on the GPU; readback only on request | S-M | Output ownership and lifetime |
| Region grouping | Group pages into region buffers and draw ranges | M | Region size tuning, buffer churn |
| Face-direction groups | Skip back-facing geometry without LOD | S-M | Splitting buffers, preserving draw order |
| Translucency strategy | Per-page sorted index (Sodium-style) or WBOIT after visual acceptance | M-L | Quality vs frame time, adapter fallback |
| Billboard support | Entity billboards are currently correct only on the CPU path | S-M | Orientation modes, GPU parity |
| Page residency and culling | Fit large scenes without a full resident table | L | Upload stalls, page lifetime |
| Page visibility BFS | Occlusion-cull interior pages, not just frustum-cull | L | Visibility data, camera-inside cases |
| Page enclosure flag | Cheap subset of visibility for solid stress scenes | M | Camera-inside cases |
| GPU-driven/grouped draws | One encoder, region draws, indirect draws | M | Driver portability |
| Frame transport | Deliver frames to an independent process at 60 fps | M-L | Bandwidth, latency, platform APIs |
| Admission and telemetry | Report limits and predicted frame time | S | Honest contract, VRAM probe |
| Frame pacing | Drop stale camera updates; avoid queue buildup | S | Latency under load |
| Variable-size targets | Recreate/pool render targets when the window size changes | S | Memory churn, dimension limits |

LOD is not on this list. It is explicitly rejected.

## Frame Transport

The upstream is independent, so an in-process `wgpu::Texture` is not the
default path. Options:

| Transport | Bandwidth at 1080p60 | Bandwidth at 4K60 | Notes |
| --- | ---: | ---: | --- |
| Shared-memory raw RGBA | ~498 MB/s | ~1.99 GB/s | Readback plus copy; latest-only ring |
| Encoded H.264/HEVC | tens of MB/s | tens of MB/s | Encoder/decoder latency; quality |
| D3D12 shared texture | 0 | 0 | Windows-only; complex; later |
| In-process GPU texture | 0 | 0 | Only for Rust callers in the same process |

For local independent processes, a shared-memory ring with raw RGBA is the
simplest 1080p60 path. For 4K or remote callers, an encoded stream is more
realistic. The control plane stays newline-delimited JSON; frames must not
travel as base64 or PNG. The frame descriptor should carry sequence number,
width, height, format, color space, and a shared-memory offset or encoded byte
range.

Recommended order: shared-memory raw frames for local 1080p, encoded stream for
4K/remote, shared GPU texture later if both sides are on Windows and need true
zero-copy.

## Service Shape

Proposed additive protocol messages:

```text
hello.interactive: {
  available, maxWidth, maxHeight, maxVisibleTriangles,
  frameFormats, transports
}

session.open   { input, materials, options } -> { session, sceneInfo }
session.frame  { session, camera, width, height, frameId } -> { frame descriptor }
session.close  { session }
session.stats  { session } -> { fps, visibleTriangles, gpuMs }
```

The control plane must support latest-only camera updates, backpressure, and
stale-frame dropping. A session is normally single-client; a worker can host one
interactive session at a time, matching the existing one-job-at-a-time service
lifecycle. Multi-session support requires an explicit VRAM budget.

## Subcommand Shape

A subcommand such as `blockscope engine` runs a headless local session for
diagnostics, benchmarks, and same-machine upstreams. It accepts the same
scene/material options as `render`, plus frame size, frame rate, frame limit,
transport, and a camera script or stdin control stream. It must not open a
window.

The existing `serve` command exposes the same session through the protocol
above. The subcommand and `serve` should share the library session type so
camera, output, culling, and statistics cannot drift.

## Architecture

```text
blockscope-engine (library)
  Engine::open(input, materials, limits)
    -> SceneSession { scene, mesh, snapshot, textures, bounds }
  SceneSession::frame(camera, size) -> Frame
    -> stable frame origin
    -> page residency / culling
    -> opaque + cutout instanced draws
    -> translucent instanced WBOIT
    -> composite into reusable RGBA texture
  FrameSink
    -> shared-memory ring (independent process, raw RGBA)
    -> encoded stream (remote/4K)
    -> in-process texture (optional Rust caller)

blockscope engine (subcommand)
  -> same SceneSession, headless, script/stdin camera input

blockscope serve (protocol)
  -> session.open/frame/close, control plane + frame transport
```

Proposed module boundary:

| Module id | Responsibility | Depends on |
| --- | --- | --- |
| `scene-prep` | parse, mesh, materials, entity merge, bounds | existing crates |
| `render-session` | camera, atlas, culling, GPU passes, reusable frame texture | `scene-prep`, GPU backend |
| `frame-transport` | shared memory, encoded stream, optional in-process texture | `render-session` |
| `engine-api` | library surface, lifecycle, admission, telemetry | `render-session` |
| `engine-cli` | subcommand and camera input | `engine-api` |
| `serve-session` | protocol messages and external transport | `engine-api`, `frame-transport` |
| `page-residency` (later) | page cache and culling | `scene-prep`, `render-session` |

Build order: `scene-prep` -> `render-session` -> `engine-api` + `engine-cli` ->
`frame-transport` + `serve-session` -> `page-residency`.

This is a proposed capability map, not an approved plan. The module ids are
stable names for follow-up specs.

## Testing Strategy

- Camera contract tests: orthographic/perspective, orbit/free, fit, aspect,
  resize, stable origin, invalid input.
- Headless frame tests: same camera and scene produce the same image as the
  existing session within a recorded tolerance; cutout and translucent included.
- Translucency parity: per-page sorted index against the CPU reference; WBOIT
  against both, with a recorded visual tolerance if it is selected.
- Page culling tests: frustum, face groups, enclosed pages skipped outside the
  shell, camera inside the shell, visibility BFS boundary cases.
- Admission tests: visible-triangle budget, VRAM override, memory/thread limits,
  clear diagnostics.
- Frame transport tests: shared-memory ring sequence, latest-only drop,
  backpressure, close/reopen, client disconnect.
- Variable-size tests: target recreation, max texture dimension, aspect changes.
- Protocol tests: additive messages, unknown fields, version negotiation.
- Benchmark harness: fixed camera paths, report p50/p95 frame time, visible
  triangles, GPU time, and delivered FPS at 720p/1080p/4K.
- Existing CPU goldens, CLI output, and service v4 behavior unchanged.

## Risks and Mitigations

| Risk | Impact | Mitigation |
| --- | --- | --- |
| 60 fps claim drifts beyond normal scenes | High | Publish visible-triangle budget; classify stress scenes as best effort |
| No LOD fallback for over-budget scenes | Medium | Page/enclosure/frustum culling; explicit lower-FPS mode |
| Frame transport cannot sustain 4K60 | High | Shared memory for local 1080p; encoded stream for 4K/remote |
| Windows VRAM detection is a 2 GiB floor | High | Real probe or explicit budget |
| Page upload stalls while moving | Medium | Async upload, prefetch, LRU, camera-motion-aware priority |
| CPU translucent projection | Medium | Per-page sorted index first; WBOIT only after visual acceptance |
| Billboards render incorrectly | Medium | Shader billboards or reject scenes with billboards |
| Multiple clients exhaust VRAM | Medium | One interactive session per worker; budgeted multi-session later |
| Device loss / driver reset | Medium | Recreate session or fail the client cleanly |
| Camera API convention errors | Medium | Structured camera plus validated raw-matrix escape hatch |
| Output color space mismatch | Low | Document premultiplied RGBA; optional conversion |

## Alternatives

1. **LOD.** Rejected by product decision because it loses projection detail.
2. **Dynamic internal resolution.** Opposite trade-off: keeps geometry cost,
   reduces fill cost. Useful for fill-bound scenes, not for triangle-bound ones.
3. **Temporal reprojection / frame reuse.** Could reduce repeated work while
   the camera moves slowly, but it is not exact full-detail rendering and needs
   disocclusion handling. Not a v1 solution.
4. **GPU-driven ray casting / voxel rendering.** Could bypass triangle
   throughput, but it is a different renderer and does not preserve the current
   model/atlas pipeline without a large rewrite. Not recommended.
5. **glTF/GLB export.** A cheap inspection path for external viewers, not an
   engine API.

## Recommendation

Follow the implementation order and gates above. In parallel with step 1,
extract `scene-prep` and a headless `SceneSession` from the existing CLI path;
that is structural work and does not change rendering behavior. Add the
caller-controlled orthographic orbit camera while doing step 2, because the
no-readback frame path needs a camera contract to test against.

Do not start with translucency, page culling, and shared memory at the same
time. The translucency strategy needs a visual-acceptance decision; page culling
needs per-page draw ranges; shared memory needs a frame path worth transporting.
The order is chosen so each later step has a measurable foundation.

Use Sodium as the reference for region grouping, face-direction groups, and
page visibility BFS. Use its per-section translucent sorting as the
quality-preserving baseline before accepting WBOIT. Do not copy Sodium code; its
license is Polyform Shield, not a permissive one.

Do not claim a universal 60 fps guarantee. The honest contract is: normal scenes
target 60 fps at the caller's window size; stress or over-budget scenes report
their limits and may run below 60 fps. Perspective orbit is the recommended
second camera mode after the orthographic MVP.

## Open Questions

1. For the first version, is orthographic orbit enough, or is perspective orbit
   required immediately?
2. Is a free-fly camera required, or can the upstream implement it by sending a
   raw view/projection matrix?
3. What is the maximum requested window size: 4K, 8K, or bounded by GPU texture
   limits?
4. For local independent processes, is a shared-memory ring acceptable, or must
   the first version use an encoded stream?
5. What should the engine do at a hard memory/thread limit: reject the session,
   return a best-effort frame rate, or shrink internal render targets?
6. Should the camera API be a structured `CameraSpec`, a raw matrix, or both?
7. Should the subcommand be named `blockscope engine`, and is protocol v5
   acceptable for the additive session messages?

## Approval Gate

This document is a feasibility study followed by a proposed scope. It does not
implement the engine. The next step is to answer the open questions, then write
`tasks/3d-interactive-engine-spec.md` with the approved objective, scene and
hardware envelope, camera contract, transport, success criteria, commands, and
boundaries before any engine code is written.
