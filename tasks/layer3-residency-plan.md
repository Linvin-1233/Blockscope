# Plan: Residency on the compact arena (Layer 3)

Spec: `tasks/interactive-framerate-layers-spec.md`, "Layer 3: Residency".

## Components

| Component         | File                                            | Change                                                                                                          |
| ----------------- | ----------------------------------------------- | --------------------------------------------------------------------------------------------------------------- |
| Slotted arena     | `crates/render/src/rasterizer/gpu/residency.rs` | Replace per-page `wgpu::Buffer` with one arena buffer, `Slot` free list, slot-relative `[(u32, u32); 6]` ranges |
| Compact page draw | `crates/render/src/rasterizer/gpu/backend.rs`   | New `draw_compact_pages` (one `set_vertex_buffer`, dynamic-offset region uniform per slot)                      |
| Region uniforms   | `crates/render/src/rasterizer/gpu/frame.rs`     | `RegionUniforms`, `build_region_uniforms` become `pub(super)`                                                   |
| Async build       | `residency.rs`                                  | Scoped worker thread meshes + qualifies the frame's page budget                                                 |
| Tests             | `crates/render/tests/gpu.rs`                    | Arena buffer count, oversize fallback, static-camera convergence                                                |
| Bench             | `crates/cli/examples/page_residency_bench.rs`   | Report p50 ms/frame and `set_vertex_buffer` per frame                                                           |

## Order

1. Arena + draw together (the draw needs the arena; splitting them leaves a
   non-compiling middle). Parity tests `gpu_page_residency_*` are the gate.
2. Async build. Gate: the parity tests and the new static-camera test.
3. New tests. Gate: all green without `BACKEND_UNAVAILABLE`.
4. Bench + docs.

## Risks

- **Oversize pages.** A 16^3 page of a checkerboard has 3 * 16^3 = 12,288
  faces. `SLOT_QUADS` is set to exactly that; greedy meshing only reduces it.
  Pages that exceed it use a per-page fallback buffer through the existing
  instance pipeline so the image never changes.
- **Stale binary after `.wgsl` edits.** Not applicable: no shader edits.
  Still force mtime before test runs and watch for `skipping:`.
- **Slot lifetime.** A page evicted and re-requested must not read a slot
  another page now owns. Slots are released only in `evict_page` and the
  page is removed from the map in the same step.
- **Region uniform stride.** Dynamic offsets are padded to
  `min_uniform_buffer_offset_alignment`; reuse `build_region_uniforms`.

## Verification

```bash
cargo test -p blockscope-render --features gpu --test gpu gpu_page_residency
cargo test -p blockscope-render --features gpu --test gpu
cargo fmt --all --check
cargo clippy --workspace --all-targets --features blockscope-render/gpu,blockscope-cli/gpu -- -D warnings
cargo run --release -p blockscope-cli --features gpu --example page_residency_bench -- \
  D:/vscodeProj/Blockscope/fixtures/private/000001.litematic \
  D:/vscodeProj/Blockscope/fixtures/private/texture/26.2-Fabric.jar 1280 720 4 512 200
```
