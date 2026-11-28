# Plan: Interactive Region Pipeline

Spec: `tasks/interactive-region-pipeline-spec.md`

## Overview

Replace the interactive path of `GpuFrameSession` with a compact-instance,
region-arena pipeline. The offline `new` constructor, `GpuRenderSession`,
`PageResidencySession`, CPU goldens, and `animate`/`serve` defaults are
unchanged. `new_interactive` becomes the compact pipeline; `new_interactive_wboit`
is kept as a measurement baseline: its opaque/cutout half moves onto the compact
arena so the comparison stays apples-to-apples, while its translucent half keeps
the 92-byte instanced WBOIT path unchanged.

## Architecture Decisions

- **Two arenas per region, not one.** `CompactQuad` (32 B) and `GpuQuad` (92 B)
  have different strides, so they cannot share a vertex buffer. Each region
  owns a compact arena and a fallback arena. The fallback arena is global per
  the approved open question, so in practice: one compact arena per region plus
  one global fallback buffer.
- **The compact shader is a separate WGSL entry point and pipeline.** The
  existing `instance.wgsl` stays byte-identical for the offline `new` path and
  for the fallback buffer. A new `compact.wgsl` handles `CompactQuad`. This
  keeps the offline parity tests untouched.
- **Face group is a pipeline constant.** Seven compact pipelines are created
  once in `GpuContext`, one per face group, each with a different
  `PipelineCompilationOptions::constants` value. The vertex shader has no
  normal unpacking and no corner-selection branches.
- **Corner reconstruction uses the existing `GpuCamera`** (right/up/forward +
  scale). The spec said "single matrix multiply"; the existing camera uniform
  already encodes the orthographic basis, so the compact VS reuses it with one
  `dot` per axis but without the per-vertex branch and unpacking overhead. A
  true `mat4` can come with perspective; it is not needed for parity now.
- **Timestamp queries are requested only if the adapter supports them.** The
  device is process-wide, so the request happens in `create_device` and is
  gated by `adapter.features()`. Offline callers ignore the extra feature.
- **`resident_bytes` is computed from the real arenas** after encoding, not
  from `statistics.opaque_quads * 92`. Admission uses the real value.

## Dependency Graph

```text
T1 CompactQuad record + encode + qualify tests
    |
T2 compact.wgsl + 7 pipelines + layout + GPU parity (vs flat new)
    |
T3 region arena build (compact per region, global fallback) + draw loop rewrite
    |  \-- new_interactive_wboit rewired onto the compact arena as baseline
    |
T4 timestamp queries + statistics fields + bench p50/p95
    |
T5 billboard rejection (BILLBOARD_UNSUPPORTED)
    |
T6 bench harness + hollow textured fixture + record numbers
```

T1 and T2 are sequential because the pipeline layout depends on the record.
T4 and T5 are independent of each other but both depend on T3's draw loop.
T6 is last because every number it records must come from the final pipeline.

## Task List

### Task 1: `CompactQuad` record and encoder

**Files:** `crates/render/src/rasterizer/gpu/instance.rs`

- Add `CompactQuad` (32 bytes, `repr(C)`, Pod/Zeroable) with the spec layout.
- Add `compact::qualify(page, quad, region_origin) -> Option<CompactQuad>`.
  Qualify requires: `QuadPositions::Grid`, `QuadNormal::Axis`, no billboard,
  every corner inside `[0, REGION_BLOCKS * 16)` in region-local 1/16 units,
  extents fit `u16`, UV rect fits `u16` per component.
- Add `compact::face_group(record) -> usize` consistent with `face_group`.
- Add `compact::corner_positions(record) -> [[f32; 3]; 4]` returning the same
  page-local ordering `page.quad_positions` produces. This is the CPU mirror
  used by tests and by the parity check.
- Tests: size 32, align 4, layout offsets; qualify accepts a stone face;
  qualify rejects off-grid, float normal, billboard, oversized extent, and
  out-of-region quads; round-trip positions match `page.quad_positions` to
  within 1/16 block; UV rect decodes to the original `quad.uvs()`.

**Acceptance:** unit tests pass; `cargo test -p blockscope-render --features gpu --lib`.

### Task 2: compact shader and pipelines

**Files:** `crates/render/src/rasterizer/gpu/compact.wgsl` (new),
`backend.rs`, `compact.rs`

- `compact.wgsl`: vertex input is `CompactQuad`; corners come from a
  `corner_index(vertex_index)` helper and a two-term offset; position =
  `(origin_units + offset * size) / 16 + region_origin`; clip position uses
  the same operation order as `instance.wgsl` so the image matches.
- Six pipelines created once in `init_context`, each with
  `constants: FACE_GROUP = N`. The face group constant selects the tangent
  axes and normal axis; no per-vertex backface test is needed because face
  groups are culled on the CPU.
- Face shade is passed in a 6-entry uniform (`FaceShades`) computed on the
  CPU with `LightingProfile::face_shade`, not recomputed in the shader. This
  avoids shader FMA differences changing the last bit of the shade value.
- Region origin is a uniform with dynamic offsets, one slot per region.
- `compact::layout()` with 7 attributes.
- Test: pipeline creation succeeds and the layout stride matches the record.
  The byte-for-byte parity gate is in Task 3, where the arena first makes a
  compact draw possible.

**Acceptance:** `cargo test -p blockscope-render --features gpu --lib`
passes with the pipelines built; offline `gpu.rs` tests unchanged.

### Task 3: region arena and draw loop

**Files:** `frame.rs`, `backend.rs`, `tests/gpu.rs`, `lib.rs`, CLI bench

- `build_regions` encodes compact records per region into one buffer per
  region with 7 contiguous face-group ranges; fallback quads go to one global
  `GpuQuad` buffer with 7 ranges.
- `ResidentRegion` gains `compact: wgpu::Buffer`, `compact_ranges`, `bounds`.
  `GpuFrameSession` gains `fallback: Option<ResidentBatch-with-ranges>`.
- `draw_regions` becomes: for each visible region, `set_vertex_buffer` once,
  then for each visible face group `set_pipeline(group)` + `draw`. The fallback
  buffer is drawn once after the regions with the same 7-pipeline loop.
- `resident_bytes` = compact bytes + fallback bytes. Admission check uses it.
- **Keep `new_interactive_wboit` as the comparison baseline.** It is rewired
  onto the compact arena: opaque/cutout draws use the same compact region loop;
  translucent quads stay as 92-byte `GpuQuad` in `GpuTranslucentResident` and
  go through the unchanged `instance_wboit_pipeline`. Mark the constructor
  `#[doc(hidden)]`-free but document it as "measurement baseline, not a
  shipping path". `gpu_interactive_wboit_stays_visually_close` stays.
- Tests: arena ranges cover the buffer exactly, contiguous, no gaps, no
  overlap; `gpu_interactive_session_culls_without_changing_the_image` still
  passes; a scene with one entity off-grid quad renders correctly through the
  fallback buffer.

**Acceptance:** draw count = visible regions x visible face groups (+ fallback
groups); image byte-identical to `new` on `stone_scene` and `four_page_scene`;
`new_interactive_wboit` still passes its visual-closeness test.

### Task 4: timestamp queries

**Files:** `backend.rs`, `frame.rs`, `rasterizer.rs`, `tests/gpu.rs`

- `create_device` requests `TIMESTAMP_QUERY` when `adapter.features()` has it;
  `GpuContext` records `timestamp_supported`.
- `GpuFrameSession` owns a `QuerySet` (4 entries) and a resolve buffer.
  The region pass records `timestamp_writes` (begin/end); the translucent
  `draw_parts` call gets an optional begin/end pair.
- `GpuStageTimings` gains `gpu_opaque_us`, `gpu_translucent_us`,
  `gpu_frame_us`, and `gpu_time_source: &'static str` (`"timestamp"` or
  `"wall_clock"`), all `#[serde(default)]`.
- Readback of the resolve buffer happens in `wait_for_gpu` and after
  `render_frame`; `render_frame_no_readback` leaves the resolve pending until
  the next wait or the next frame's begin.
- Tests: when supported, resolution > 0 and `gpu_frame_us > 0` after a frame;
  when unsupported, source is `"wall_clock"` and the fields are zero.

**Acceptance:** `gpu_reports_stage_timings` extended; offline tests unchanged.

### Task 5: billboard rejection

**Files:** `frame.rs`, `error.rs`, `tests/gpu.rs`

- `new_interactive` returns `RenderErrorCode::BillboardUnsupported` with the
  billboard count when `mesh.has_billboards()`. `new` is unchanged.
- Test: a scene with a billboard quad is rejected; `new` still renders it.

**Acceptance:** test passes; `RenderErrorCode` serializes as
`BILLBOARD_UNSUPPORTED`.

### Task 6: bench harness and recorded numbers

**Files:** `crates/cli/examples/frame_session_bench.rs`, `docs/performance.md`

- Bench prints p50/p95 frame time, visible quads, drawn/total regions,
  compact/fallback counts, resident bytes, GPU time per pass with source.
- Add `--camera-script` support: a list of `yaw,elevation,zoom` lines so the
  p95 covers camera motion, not only a static frame.
- Add a textured hollow fixture under `fixtures/private/` (not committed) and
  record 720p/1080p numbers in `docs/performance.md` and the plan.

**Acceptance:** numbers for `000002` color, `2w...` color, and the hollow
textured build are recorded with the measurement method.

## Checkpoints

- After T2: compact path parity byte-for-byte on `stone_scene`.
- After T3: `000002` color resident bytes < 50% of the previous 201.9 MB;
  all existing GPU tests pass.
- After T4: every timing number in the bench has a source marker.
- After T6: numbers recorded; ready for review.

## Risks and Mitigations

| Risk | Impact | Mitigation |
| --- | --- | --- |
| Compact corner table disagrees with `quad_positions` ordering | High (image flipped) | `corner_positions` CPU mirror tested against `page.quad_positions` before the shader is written |
| `[i16; 3]` region-local origin overflows for entity quads at region edges | Medium | Qualify rejects out-of-range; fallback catches it |
| Seven pipelines inflate shader compile time | Low | Created once per process; measured in `setup_us` |
| Timestamp query unsupported on CI adapters | Low | Source marker; tests skip when unsupported |
| WBOIT baseline drifts from the compact opaque path | Medium | T3 rewires both interactive constructors through the same region loop; the visual-closeness test guards it |

## Open Questions

- None blocking. Region size, translucent compact records, and fallback arena
  placement are decided for this plan.
