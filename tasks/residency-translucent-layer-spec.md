# Spec: Residency Translucent Layer

**Status:** implemented 2026-12-05 for the reported preview defect; performance matrix pending
**Date:** 2026-12-04
**Parent:** `tasks/interactive-framerate-layers-spec.md`, "Layer 3: Residency".
Follows `tasks/residency-selection-cache-spec.md`.

## Objective

Implementation and local measurements: `docs/performance-interactive.md`,
"Residency transparency and incomplete previews, 2026-12-05". Synthetic CPU
coverage, atomic budget admission, host-cache revisit, overflow, and layer
counter regressions are in `gpu_residency_translucent.rs` and the encoder
unit tests. The complete before/after performance matrix below remains a
follow-up; full residency is not possible for `000002` under the measured
512/1024 MiB budgets.

`PageResidencySession` draws no translucent geometry. `encode_page`
skips every quad whose layer is `Translucent`, and `draw_frame` has no
translucent pass. On `四边形大宗` that is 13,016 quads (26,032
triangles, 7.3 percent of the mesh) that the CPU path draws and the
interactive path does not: a red glass wall, a white glass panel, and
the glass structure at the front all disappear, and what is behind
them shows through instead. A user comparing the two renders sees a
different machine.

The frame session already has the machinery: `targets::create` builds
the WBOIT accumulate and reveal targets and the composite bind group
when the adapter supports the format, `GpuContext` holds
`compact_wboit_pipelines`, and `backend::draw_compact_regions_wboit`
draws a translucent arena and composites it. The residency session
already calls `targets::create`, so its targets carry the WBOIT pair
today and nothing uses them.

This slice wires the translucent layer into the residency session on
that existing machinery, with per-page allocations that follow the
opaque layer's rules: one arena bind per frame, a dynamic uniform
offset per page, one draw per (page, visible face group).

Who benefits: anyone looking at a scene with glass, water, ice,
stained glass, slime, honey, or a waterlogged layer through the
interactive path. On a build those are windows and water features; on
`四边形大宗` they are a third of the visible image.

Success looks like: `四边形大宗` through the residency session shows
the same translucent surfaces as the CPU render, at every tested
camera; the opaque layer's bytes, frame time, and counters are
unchanged; a page with no translucent quad costs nothing.

## Scope

### Encoding

- `encode_page` stops skipping translucent quads. It splits a page's
  quads into two sets: opaque and cutout as today, and translucent.
  Each set is encoded independently: `compact::qualify` first, the full
  `GpuQuad` record as the fallback. `PageRecords` gains
  `translucent: Vec<CompactQuad>`, `translucent_ranges`, and the
  fallback equivalent.
- The translucent fallback records live in their own arena, not the
  opaque fallback arena: they draw through a different pipeline (the
  instance WBOIT pipeline) and are charged separately.

### Residency session

- Two new arenas beside the opaque pair: `translucent_compact:
  ByteArena` (32-byte records) and `translucent_fallback:
  FallbackArena` (92-byte records). A page takes one allocation in
  each, in the same load step as its opaque allocations, and releases
  them in `evict_page`.
- `draw_frame` draws the translucent layer after the opaque and cutout
  passes: clear the accumulate and reveal targets, draw the compact
  translucent ranges through `compact_wboit_pipelines` and the fallback
  ranges through the instance WBOIT pipeline, then composite. The
  opaque depth target is tested but not written, so opaque geometry
  occludes translucent quads and translucent quads do not occlude each
  other, exactly as `draw_compact_regions_wboit` does.
- The new draw is one `set_vertex_buffer` per translucent arena per
  frame, with the page origin supplied through the page's existing
  region uniform slot. `vertex_buffer_binds_per_frame` counts four at
  most (compact opaque, opaque fallback, translucent compact,
  translucent fallback).
- Budget: translucent allocation bytes are charged against `max_bytes`
  in the same load step, and the loader stops at the first page that
  does not fit, as it does for the opaque layer.
- The host cache stores the enlarged `PageRecords`; a revisit uploads
  both sets.
- Statistics: `translucent_triangles` is filled from the drawn
  translucent quads; `cutout_triangles` from the cutout quads the
  compact record flags, instead of both staying zero.
- When the adapter does not support the WBOIT format, `targets.wboit`
  is `None` and the session cannot draw the layer. It then refuses a
  scene that has translucent quads with `BACKEND_UNAVAILABLE` naming
  the adapter, rather than silently drawing a scene without them.

### Non-goals

- A sorted translucent path for the residency session. WBOIT is
  order-independent and the frame session already measures it as the
  better path; a per-page sort would be a second implementation to
  maintain.
- Entity geometry. `PageMesher` does not read `region.entities` and
  that is a separate, larger gap.
- Changing the frame session or the offline paths.
- Per-page translucent occlusion. The page search treats a translucent
  page as it treats any other; a glass wall does not close a page face
  because the graph's predicate requires opaque full cubes, which is
  already correct.

## Commands

```bash
cargo test -p blockscope-render --features gpu --lib residency
cargo test -p blockscope-render --features gpu --test gpu gpu_page_residency
cargo test -p blockscope-render --features gpu --test gpu
cargo fmt --all --check
cargo clippy --workspace --all-targets --features blockscope-render/gpu,blockscope-cli/gpu -- -D warnings
cargo run --release -p blockscope-cli --features gpu --example page_residency_bench -- \
  D:/vscodeProj/Blockscope/fixtures/private/四边形大宗.litematic \
  D:/vscodeProj/Blockscope/fixtures/private/texture/26.2-Fabric.jar 1280 720 1 512 200
```

## Project Structure

```
crates/render/src/rasterizer/gpu/residency_encode.rs   → translucent split, PageRecords fields
crates/render/src/rasterizer/gpu/residency.rs          → two translucent arenas, draw, composite, budget, statistics
crates/render/src/rasterizer/gpu/backend.rs            → draw_compact_pages_wboit: one bind, per-page dynamic offset, fallback, composite
crates/render/src/rasterizer/gpu/residency_cache.rs    → nothing; PageRecords is shared
crates/render/tests/gpu.rs                             → translucent parity, budget, refusal on an adapter without WBOIT
crates/cli/examples/page_residency_bench.rs            → translucentTriangles in the JSON
docs/performance-interactive.md                        → "Residency translucent layer" row for 四边形大宗
tasks/todo.md
```

## Code Style

Rust, `rustfmt`, 4 spaces, max width 100. `//` comments explain intent.

```rust
// Example: the translucent pass in draw_frame, after the opaque draws.
if let Some(wboit) = &self.targets.wboit
    && (!translucent_draws.is_empty() || !translucent_fallback.is_empty())
{
    backend::draw_compact_pages_wboit(
        device, queue, wboit, &self.targets.color_view, &self.targets.depth_view,
        &self.camera_bind_group, &self.region_uniforms, &self.face_shade_bind_group,
        self.translucent_compact.buffer(), &translucent_draws,
        self.translucent_fallback.buffer(), &translucent_fallback,
        self.context.compact_wboit_pipelines.as_ref(),
        &self.context.instance_wboit_pipeline, forward,
    );
}
```

## Testing Strategy

- GPU integration tests in `crates/render/tests/gpu.rs`, skipping on
  `BACKEND_UNAVAILABLE`:
  1. A scene of ice and glass blocks: the residency image at a camera
     matches the CPU sorted render under `compare_gpu_visual`'s
     coverage assertions (`cpu_only == 0`, `gpu_only == 0`) at four
     yaws. This is the test that fails today, with every translucent
     quad missing.
  2. `四边形大宗` through the residency session: `translucent_triangles`
     is within a few percent of the CPU render's 26,032, and the
     coverage assertions hold against the CPU render at the same
     camera.
  3. A scene with no translucent quad: `translucent_triangles` is 0,
     the image is byte-identical to the session before this slice, and
     no translucent arena was allocated (`arena_buffers()` unchanged).
  4. A budget that fits the opaque layer but not the translucent one:
     the loader stops, `missing_pages` is reported, and the image has
     the opaque part only, never a partially uploaded translucent
     page.
  5. The four vertex buffer binds are counted: opaque compact, opaque
     fallback, translucent compact, translucent fallback, each present
     only when it has records.
- The refusal path needs an adapter without WBOIT and cannot be forced
  on the reference card; it is covered by a unit test on the branch
  that decides it, not by a GPU test.

## Boundaries

- Always: coverage parity with the CPU render at every tested camera;
  the opaque layer's numbers unchanged; one bind per arena per frame;
  the numbers go in the doc with the command.
- Ask first: adding a sorted translucent path; charging translucent
  bytes against a separate budget.
- Never: change the opaque image at a given camera; draw a scene
  without its translucent layer silently; add a translucent pass to
  the offline paths.

## Success Criteria

- `四边形大宗` through the residency session at zoom 1 reports
  `translucentTriangles` near 26,032 and its image passes the coverage
  assertions against the CPU render. **Measured, not predicted.**
- A scene without translucent quads is byte-identical to the session
  before this slice, with the same counters.
- `000003` and `000001` rows in `docs/performance-interactive.md` are
  unchanged within noise: neither has translucent quads that reach the
  arena, or their counts are reported and the frame time is recorded.
- All existing GPU tests pass with unchanged assertions.

## Open Questions

- Whether translucent bytes should share `max_bytes` with the opaque
  layer or have their own budget. Sharing is simpler and keeps one
  number in the title bar; a separate budget would let a caller cap
  translucency independently. Default: share.
- Whether the WBOIT composite should run when the frame has no
  translucent quad. Skipping it saves a full-screen pass on the common
  opaque-only scene; the tests pin that the skip happens.
- Whether `compare_gpu_visual`'s 15 percent differing-pixel cap holds
  on a translucent scene through the residency path. The frame
  session's WBOIT path measures 11.3 percent against the CPU on
  translucent scenes; the cap may need the same number. Measured in
  the first test run, not assumed.
