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

- [ ] Factor `GpuFrameSession` frame recording from readback/resolve.
- [ ] Add a public no-readback frame output.
- [ ] Add a GPU completion/timing hook.
- [ ] Add a small GPU test comparing no-readback output with readback output.
- [ ] Benchmark a 2.3M-quad scene and report GPU time.

Acceptance: frame loop has no per-frame readback; timing is not derived from
readback; offline `render_frame` behavior is unchanged.

### Task 3: Region and face culling

- [ ] Add per-page AABB and region grouping.
- [ ] Add per-region draw ranges.
- [ ] Split opaque/cutout geometry by face direction.
- [ ] Cull regions/pages by frustum and face direction.
- [ ] Add a culling parity test.

Acceptance: culled and unculled images match; visible draw ranges shrink.

### Task 4: Engine API and subcommand

- [ ] Extract scene preparation into a shared library path.
- [ ] Add `EngineSession` and a caller-controlled orthographic camera.
- [ ] Add `blockscope engine` with a camera script/stdin.
- [ ] Add variable-size target recreation.
- [ ] Add headless integration tests.

Acceptance: a caller can open a scene and render requested sizes without a
window.

### Task 5: Independent process transport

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
