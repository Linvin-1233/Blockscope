# Spec: Compact WBOIT Translucency

**Status:** draft for review. Follows `tasks/block-state-instancing-spec.md`;
independent of the state layout.

## Objective

Make the translucent pass on `000001`-class scenes fast enough that it stops
dominating the frame. On `000001` color the translucent pass takes 3.27 s of
a 4.13 s frame (79%): 8.9M translucent quads go through the CPU-sorted path,
which rebuilds a vertex buffer per batch every frame. The instanced WBOIT
path measured 31x faster on `2w...` (511 us against 15,938 us) but cannot
run on `000001` because it stores translucent quads as 92-byte `GpuQuad`
records: 8.9M x 92 = 817 MB, over the 256 MB cap and past the budget once
added to the opaque arena.

Compact translucent records fix the byte problem: 8.9M x 32 = 285 MB. And
the compact path already has region and face-group culling; the WBOIT path
has neither.

## Scope

- Add `fs_wboit` to `compact.wgsl` with the same accumulate/reveal output
  as `instance.wgsl`'s, reading the same `VertexOutput`.
- Build six compact WBOIT pipelines, one per face group, in the shared
  context. Same blend state as the existing WBOIT pipeline.
- Encode translucent quads as `CompactQuad` into per-region arenas with
  face-group ranges, using the same `encode_arena` grouping as opaque.
  Non-qualifying translucent quads keep the 92-byte record in the fallback.
- Draw translucent regions after opaque: per visible region, per visible
  face group, one draw through the matching compact WBOIT pipeline, into
  the WBOIT accumulate/reveal targets. Composite once.
- Raise `MAX_GPU_TRANSLUCENT_BYTES` so compact translucent arenas are
  bounded by the budget check, not a fixed cap. The cap existed because
  the sorted path was assumed cheaper for large buffers; measurement
  reversed that.
- Admission counts compact translucent bytes in the resident total when
  the WBOIT session is chosen.
- Keep `new_interactive` (CPU-sorted) unchanged as the reference.

## Non-goals

- Making WBOIT the default `new_interactive` path. That is a separate
  decision after this measures.
- Per-page sorted translucency (Sodium-style). Not evaluated; WBOIT is
  order-independent and already exists.
- Entity billboards. Already rejected by `BILLBOARD_UNSUPPORTED`.

## Commands

```bash
cargo build -p blockscope-render --features gpu
cargo test -p blockscope-render --features gpu --test gpu
cargo run --release -p blockscope-cli --features gpu --example frame_session_bench -- \
  fixtures/private/000001.litematic --width 1280 --height 720 --frames 12
cargo fmt --all --check
cargo clippy --workspace --all-targets --features blockscope-render/gpu,blockscope-cli/gpu -- -D warnings
```

## Testing Strategy

- Parity: `new_interactive_wboit` with compact translucent records renders
  within the recorded tolerance of the CPU-sorted path on `stone_scene`,
  and byte-identical to the old 92-byte WBOIT path (same algorithm, same
  records, different packing).
- Bytes: `translucent_bytes()` equals translucent quads x 32 with zero
  fallback on a grid-aligned scene.
- Culling: a zoomed camera reduces translucent visible quads and drawn
  regions, as the opaque path does.
- All existing tests unchanged.

## Boundaries

- Always: offline `render`, `animate`, `serve` defaults unchanged.
- Never: change the WBOIT blend or composite math; claim a speedup before
  `000001` is measured.

## Success Criteria

- `000001` color: the translucent pass GPU time drops from 3.27 s to under
  500 ms at 720p, and the session fits the 2.35 GB budget.
- `2w...` color: translucent pass stays within 2x of the 92-byte WBOIT path
  (511 us) so the compact packing does not regress the fast scene.
- Image within tolerance on the parity scene.

## Open Questions

- Whether `new_interactive_wboit` should become `new_interactive` after this
  measures. Deferred to the result.
