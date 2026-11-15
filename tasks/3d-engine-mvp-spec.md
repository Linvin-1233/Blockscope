# Spec: Headless 3D Engine MVP

**Status:** approved to start implementation on `feat/3d-engine-mvp`.

## Objective

Add a headless interactive 3D engine for independent upstream callers without
changing the existing offline renderer. The engine keeps a prepared scene on the
GPU, accepts caller-controlled cameras, and targets 60 fps for normal scenes at
a caller-selected window size.

The first MVP is delivered in vertical slices. Each slice must build, test, and
commit before the next slice starts.

## Scope

### MVP-0: Resource budget correctness

- Probe actual VRAM on Windows (DXGI) and keep the Linux sysfs probe.
- Preserve `BLOCKSCOPE_GPU_VRAM_BYTES` as the highest-priority override.
- Expose the adapter name, detected VRAM, working-set budget, and source for
  diagnostics.
- Keep macOS on the conservative floor in this slice; document the source.
- Do not change offline CPU output, goldens, or default render behavior.

### MVP-1: No-readback frame path

- Add a GPU frame output that does not read back every frame.
- Add a GPU completion/timing hook so frame time can be measured without
  subtracting readback.
- Keep the existing `GpuFrameSession::render_frame` behavior for video and
  offline callers.

### MVP-2: Region/face/frustum culling

- Group mesh pages into regions with per-region draw ranges.
- Split opaque/cutout geometry into face-direction groups.
- Cull regions/pages by the camera frustum and face direction.
- Verify the culled image matches the unculled image at the same camera.

### MVP-3: Translucency strategy

- Evaluate a per-page sorted translucent index path (Sodium-style) before any
  WBOIT work.
- Compare it with the current CPU projection/sort against water, glass, leaves,
  and overlapping translucent surfaces.
- Only fall back to instanced WBOIT if the visual acceptance gate passes.
- Keep offline defaults unchanged.

### MVP-4: Engine API and subcommand

- Move scene preparation into a reusable library path.
- Add an in-process `EngineSession` with a caller-controlled orthographic
  camera and variable output size.
- Add a headless `blockscope engine` subcommand for diagnostics and local
  callers.
- Do not add a window, input handling, or preview UI.

### MVP-5: Independent process transport

- Add latest-only frame delivery for an independent process.
- Start with shared-memory raw RGBA for local 1080p; use an encoded stream for
  4K/remote.
- Add `serve` session messages only after the frame path and transport are
  measured.

### Non-goals

- LOD or any geometric simplification.
- Perspective camera in the first MVP.
- WBOIT in the first MVP; evaluate Sodium-style per-page translucency sorting
  before accepting an approximate path.
- Animated textures, entity animation, picking, editing, or UI.
- Changing the default offline `render`, `animate`, or `serve` behavior.

## Commands

```bash
cargo build -p blockscope-render --features gpu
cargo test -p blockscope-render --features gpu --lib
cargo test -p blockscope-cli --features gpu
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
```

GPU integration tests skip when no hardware adapter is available.

## Project Structure

```text
crates/render/src/rasterizer/gpu/budget.rs   VRAM probe and budget
crates/render/src/rasterizer/gpu/frame.rs    frame-session output path
crates/render/src/rasterizer/gpu/instance.rs quad encoding and face groups
crates/engine/                              headless engine library (MVP-3)
crates/cli/src/engine.rs                    engine subcommand (MVP-3)
crates/cli/src/serve.rs                     session messages (MVP-4)
```

## Code Style

Follow the workspace toolchain: `rustfmt`, 4 spaces, `snake_case` functions,
`PascalCase` types, `//` comments that explain intent. Keep files under 800
lines. Use Chinese only for domain comments when it clarifies intent.

## Testing Strategy

- Unit tests for budget sources, override precedence, adapter matching, and
  working-set math.
- Platform probes are exercised on the developer machine; CI skips when no
  hardware adapter exists.
- GPU tests compare no-readback and readback images on a small deterministic
  scene.
- Culling tests compare culled and unculled output and check region/face counts.
- Transport tests cover latest-only sequencing, backpressure, and disconnect.
- Existing CPU goldens and CLI tests must remain unchanged.

## Boundaries

- Always: keep the offline renderer default paths unchanged; run focused tests
  after each slice; commit each slice separately.
- Ask first: add a runtime dependency outside the render/CLI crates; change
  public protocol versions; enable WBOIT by default.
- Never: copy Sodium source; commit Minecraft assets or private `.litematic`
  files; silently fall back to a CPU slideshow; claim 60 fps for scenes outside
  the measured envelope.

## Success Criteria

- MVP-0: a 4 GB Windows adapter no longer reports a 1.29 GB working set; an
  8 GB adapter reports an 8 GB-class budget; the override wins; diagnostics show
  the source.
- MVP-1: frames render without per-frame readback and GPU time is measured.
- MVP-2: culling reduces submitted pages/vertices without changing the image.
- MVP-3: a headless caller renders a prepared scene at a requested size with a
  caller-controlled orthographic camera.
- MVP-4: an independent process receives latest-only frames at the requested
  size, with measured delivered FPS and latency.

## Open Decisions

- Maximum accepted window size (4K vs GPU texture limit).
- Shared-memory transport vs encoded stream for the first external client.
- Whether the first camera is orthographic orbit only (assumed yes).
