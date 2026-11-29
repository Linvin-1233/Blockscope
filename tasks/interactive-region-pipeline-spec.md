# Spec: Interactive Region Pipeline

**Status:** draft for review. Supersedes the pipeline shape in
`tasks/3d-engine-mvp-spec.md`; the engine API and transport scope in that
document is unchanged. Work lands on `feat/3d-engine-mvp`.

## Objective

Replace the interactive GPU path in `GpuFrameSession` with a region-arena
pipeline whose per-frame cost is driven by visible geometry and GPU work, not by
per-vertex decoding of a convenience-oriented instance layout.

The current path proves the pipeline runs, but its numbers were measured on a
solid stress cube, color-only, with almost no translucency. It has three
structural costs:

1. A 92-byte instance with 14 vertex attributes. The vertex shader indexes four
   corners, selects one with six branches, unpacks the normal from a bit field,
   and performs three dot products per vertex. This is the direct VRAM and
   vertex-bandwidth cost, and it is why a 10.7M-quad scene needs 931 MB.
2. One vertex buffer per region built from per-page encoding. Draw count is
   bounded by the region count, but the buffers are built page by page and the
   translucent layer is a separate unculled path.
3. Frame time is measured by waiting on the GPU, which serializes CPU and GPU
   and hides the real frame cost.

The goals are: halve or better the resident bytes per quad, reduce per-vertex
work to a single matrix multiply, measure pure GPU time, and keep the rendered
image identical to the current interactive path at the same camera.

## Scope

### R1: Compact axis-aligned instance

- Add a compact instance record for quads that are axis-aligned, on the
  1/16-block grid, not billboarded, and inside one region (all block geometry,
  plus entity quads that happen to qualify). Everything else falls back to the
  full record.
- Layout, 32 bytes, `repr(C)`:

  | Field | Type | Meaning |
  | --- | --- | --- |
  | `origin` | `[i16; 3]` | region-local, 1/16 block units |
  | `size` | `[u16; 2]` | extents along the two tangent axes, 1/16 block units |
  | `normal` | `u8` | axis plus sign, 6 values |
  | `texture` | `u16` | atlas rect id |
  | `color` | `[u8; 4]` | tint |
  | `ao` | `[u8; 4]` | corner AO |
  | `shade` | `u8` | 0 or 255 |
  | `flags` | `u8` | bit 0 cutout, bit 1 translucent |
  | `uv_rect` | `[u16; 4]` | Q12, relative to the texture rect |
  | `pad` | `u16` | zero |

- Quads that do not fit the compact record keep the 92-byte `GpuQuad`. Fallback
  quads are not an error; their count is reported in diagnostics.
- The shader reconstructs corners from `(origin, size, normal)` with a constant
  corner table. Face group is a pipeline constant; no per-vertex normal
  unpacking and no per-vertex corner selection by branch.
- The record is produced at scene preparation, never per frame.

### R2: Region arena

- One vertex buffer per region holding `[face group 0]...[face group 6]` as
  contiguous instance ranges, built once. Compact and fallback records live in
  separate arenas per region because they have different strides.
- One `set_vertex_buffer` per arena per frame.
- Region size stays 256 x 64 x 256 blocks. This is not tuned yet; leave it a
  constant.
- Per-frame draw count is `visible regions x visible face groups`, at most 7
  per region per arena.
- Full detail is preserved. No LOD, no simplification.

### R3: Timestamp queries

- Request `wgpu::Features::TIMESTAMP_QUERY` for the interactive session when
  the adapter supports it. The offline device setup is unchanged.
- Record `timestamp_writes` on the opaque/cutout pass and the translucent pass,
  resolve into a small buffer, and report `gpu_opaque_us`,
  `gpu_translucent_us`, and `gpu_frame_us` in frame statistics.
- Fall back to the existing `wait_for_gpu` wall clock when unsupported, and
  mark the statistic source (`timestamp` or `wall_clock`) in diagnostics.

### R4: Billboard rejection with diagnostics

- The interactive session rejects a scene that contains billboards with
  `BILLBOARD_UNSUPPORTED` and a count. No silent wrong image.
- The CPU path remains the reference for billboards.

### R5: Measurement harness

- The bench example reports p50/p95 frame time, visible quads, drawn regions,
  compact/fallback counts, resident bytes, and GPU time per pass.
- A textured hollow build fixture is the 60 fps evidence. Color-only solid
  cubes are kept as culling stress cases.
- Target: 1080p60 for normal scenes. 4K is best effort and reported as such.

## Non-goals

- Perspective camera, free camera, raw matrix camera.
- Page residency, occlusion BFS, async upload. These come after the arena.
- Changing the offline `render`, `animate`, `serve` default paths.
- Entity animation, picking, editing, UI.

## Commands

```bash
cargo build -p blockscope-render --features gpu
cargo test -p blockscope-render --features gpu --lib
cargo test -p blockscope-render --features gpu --test gpu
cargo build --release -p blockscope-cli --features gpu --example frame_session_bench
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
```

## Project Structure

```text
crates/render/src/rasterizer/gpu/instance.rs   compact record, encode, layout
crates/render/src/rasterizer/gpu/instance.wgsl  corner table + matrix VS
crates/render/src/rasterizer/gpu/frame.rs       arena build, draw loop, timing
crates/render/src/rasterizer/gpu/backend.rs     timestamp query infrastructure
crates/render/src/rasterizer/gpu/mod.rs         device features for interactive
crates/render/tests/gpu.rs                      parity, arena, timing tests
```

## Code Style

```rust
// Compact record for axis-aligned quads on the 1/16 grid inside one region.
// The shader rebuilds the four corners from origin, size, and face group.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct CompactQuad {
    origin: [i16; 3],
    size: [u16; 2],
    normal: u8,
    texture: u16,
    color: [u8; 4],
    ao: [u8; 4],
    shade: u8,
    flags: u8,
    uv_rect: [u16; 4],
    pad: u16,
}
```

## Testing Strategy

- Unit tests for the compact encode round-trip (positions, UVs, normal, layer,
  shade, tint, AO), for the qualify test (off-grid, float normal, billboard,
  cross quads, oversized extents), and for the range table.
- GPU parity test: compact path vs current `GpuQuad` path at the same camera,
  byte-for-byte on a small deterministic scene, then with a recorded tolerance
  on reference scenes.
- Arena test: per-group ranges cover exactly the buffer, each group is
  contiguous, no overlapping ranges, no gaps.
- Timestamp tests: resolution is non-zero when supported; reported time is
  positive and smaller than wall-clock completion.
- Existing CPU goldens, offline GPU parity, and CLI tests unchanged.

## Boundaries

- Always: keep offline defaults unchanged; a focused test after each slice; a
  commit per slice; report measured numbers with the measurement method.
- Ask first: adding a runtime dependency outside the render/CLI crates; changing
  protocol versions; enabling WBOIT by default.
- Never: copy Sodium source; commit Minecraft assets or private `.litematic`
  files; silently render billboards wrong; claim 60 fps outside the measured
  envelope.

## Success Criteria

- R1: a 10.7M-quad scene uploads less than 500 MB (currently 931 MB), and the
  compact path's image matches the current interactive path at the same camera.
- R2: per-frame draw count is `visible regions x visible face groups`, and the
  image is unchanged.
- R3: frame statistics report GPU time separated by pass with a source marker,
  and offline behavior is unchanged.
- R4: a billboard scene is rejected with a diagnostic instead of rendering
  wrong.
- R5: the bench prints p50/p95 and a method marker for every timing number.

## Open Questions

1. Region size: 256x64x256 (current) vs 128x64x128 (Sodium's). Untuned.
2. Translucent compact records: should translucent quads use the compact form
   too, or stay on the CPU-sorted path until the region sort is decided?
3. Fallback arena: is a per-region fallback arena acceptable, or should
   fallback quads be pooled into one global buffer drawn after the regions?
