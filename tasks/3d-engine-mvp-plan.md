# Plan: Headless 3D Engine MVP

Spec: `tasks/3d-engine-mvp-spec.md`

## Task list

### Task 1: VRAM budget correctness

- [x] Add a Windows DXGI VRAM probe.
- [x] Keep Linux sysfs and the environment override.
- [x] Add a `VramSource` diagnostic and expose adapter budget info.
- [x] Add unit tests for override precedence and adapter selection.
- [x] Verify on the reference 4 GB Windows host.
- [x] Run `cargo test -p blockscope-render --features gpu --lib`.

Result: the reference GTX 1650 SUPER reports 4,120,903,680 bytes VRAM from
`windows-dxgi` and a 2,472,542,208-byte working set instead of the old 1.29 GB
floor. `blockscope_render::gpu_adapter_info()` exposes the source.

Acceptance: the 4 GB card reports a 4 GB-class VRAM value instead of the 2 GiB
floor; override still wins; CPU goldens unchanged.

### Task 2: No-readback frame path

- [x] Factor `GpuFrameSession` frame recording from readback/resolve.
- [x] Add a public no-readback frame output.
- [x] Add a GPU completion/timing hook.
- [x] Add a small GPU test comparing no-readback output with readback output.
- [x] Benchmark a 2.3M-quad scene and report GPU time.

Result: `GpuFrameSession::render_frame_no_readback` leaves the frame in
`frame_texture()` and `wait_for_gpu()` waits for completion. The parity test
matches the readback image byte-for-byte.

Reference measurements, 000002 color-only, 2.30M quads, 12 threads:

| Size | Readback frame | No-readback frame | No-readback FPS |
| --- | ---: | ---: | ---: |
| 1280x720 | 17.95 ms | 11.9 ms | 84.1 |
| 1920x1080 | 20.3 ms | 14.3 ms | 70.1 |

The 10.66M-quad scene measured 51.8 ms/frame (19.3 FPS) at 1280x720 without
readback; its CPU translucent projection alone is 17.0 ms, which is the next
target. These are wall-clock completion numbers, not timestamp-query GPU times.

Acceptance: frame loop has no per-frame readback; timing is not derived from
readback; offline `render_frame` behavior is unchanged.

### Task 3: Region and face culling

- [x] Add per-page AABB and region grouping.
- [x] Add per-region draw ranges.
- [x] Split opaque/cutout geometry by face direction.
- [x] Cull regions/pages by frustum and face direction.
- [x] Add a culling parity test.

Result: `GpuFrameSession::new_interactive` groups pages into 256 x 64 x 256
block regions, splits opaque/cutout instances into seven face groups, and draws
all visible regions in one render pass. The culling parity test matches the flat
path byte-for-byte.

Reference measurements:

| Scene | Regions | Visible quads | 720p | 1080p |
| --- | ---: | ---: | ---: | ---: |
| `000002` color | 24 | 1.15M / 2.30M | 7.1 ms, 140 FPS | 8.2 ms, 122 FPS |
| `2w...` color | 99 | 5.28M / 10.66M | 36-47 ms, 21-27 FPS | not measured |

Frustum culling is implemented but does not reduce region count with the
current auto-fit camera: the camera always frames the whole scene, so every
region is on screen. Face-group culling is active and halves the submitted
quads. Frustum culling becomes measurable when the caller-controlled
orbit/zoom camera lands in Task 4.

Acceptance: culled and unculled images match; visible draw ranges shrink.

### Task 4: Translucency strategy

- [x] Add an opt-in instanced WBOIT path (`new_interactive_wboit`) and compare
      it with the sorted CPU path.
- [ ] Build a per-page sorted translucent index path (Sodium-style).
- [ ] Compare the per-page path with the current CPU projection/sort on water,
      glass, leaves, and overlapping translucent surfaces.
- [x] Keep offline defaults unchanged; WBOIT is not enabled by default.

Result: instanced WBOIT stays visually close on the parity scene (0 differing
pixels there) but is slower on the 10.66M-quad stress scene: 46.2 ms/frame
versus 36.6 ms/frame for the sorted CPU path. On `000002` color it is neutral
(7.1 ms versus 7.1 ms). WBOIT remains opt-in and is not the default interactive
translucency path. A per-page sorted index path is still open.

Acceptance: translucent ordering is accepted on the reference scenes; the frame
path is no longer dominated by CPU projection; WBOIT is not enabled by default.

### Task 5: Engine API and subcommand

- [x] Add caller-controlled orthographic camera target and zoom with a stable
      frame origin.
- [ ] Extract scene preparation into a shared library path.
- [ ] Add `EngineSession` and a caller-controlled orthographic camera.
- [ ] Add `blockscope engine` with a camera script/stdin.
- [ ] Add variable-size target recreation.
- [ ] Add headless integration tests.

Result: `RenderOptions.camera_target` and `camera_zoom` now work, and the frame
session keeps its original GPU frame origin when the camera pans or zooms. A
synthetic two-region test culls 1 of 2 regions under an 8x zoom. On the `2w...`
stress scene, 4x zoom reduced drawn regions from 99 to 58 and visible quads from
5.28M to 3.69M, but the zoomed view was fill/overdraw-bound and slower; culling
alone is not a speedup for that view.

Acceptance: a caller can open a scene and render requested sizes without a
window.

### Task 7: Page residency for jar variants

- [x] Add a public `PageMesher` that builds one 16x16x16 page on demand from
      the scene and material catalog, without retaining the full mesh.
- [x] Add a GPU page cache keyed by page origin with fixed page and byte
      budgets.
- [x] Build the desired page set from the camera target/zoom and frustum;
      evict pages outside the desired set.
- [x] Draw resident pages with per-page ranges.
- [ ] Build/upload pages asynchronously so a page miss does not stall the
      render thread.
- [ ] Replace per-page draws with an arena or multi-draw path; the current
      per-page draw cost is too high.
- [ ] Add page-level occlusion/visibility BFS.

Result: `PageResidencySession` renders `000002 jar` from a bounded cache without
buildings the full mesh. At 64x64, 4x zoom, 256 MB budget, 40 frames:

```text
desiredPages=10666 residentPages=919 loadedPages=919 missingPages=9747
visibleQuads=1459520 loadMs=24809.6
```

The page allocator/eviction works, but per-page vertex-buffer switching and
draw calls dominate: 919 pages take about 0.6 s per frame on the reference card.
The next requirement is an arena/multi-draw path, not more page budgeting. The
current resident page path also renders only opaque/cutout geometry; translucent
page content is not wired yet.

Acceptance is not met for interactive jar rendering until the per-page draw cost
is removed.

### Task 6: Independent process transport

- [ ] Add latest-only shared-memory frame delivery.
- [ ] Add a small client/harness.
- [ ] Measure delivered FPS and latency at 1080p.
- [ ] Add `serve` session messages after transport is proven.

Acceptance: an independent process receives frames at the requested size and the
measurements are recorded.

## Gates

- After Task 1: budget diagnostics are correct.
- After Task 2: real GPU frame time is available.
- After Task 3: visible geometry ratio is known.
- After Task 4: headless API works end to end.
- After Task 5: external integration cost is measured.

## Isolation

All engine work stays on `feat/3d-engine-mvp`. The offline renderer's default
paths and CPU goldens must remain unchanged.
