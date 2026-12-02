# Plan: Residency Arena Grows on Demand

Spec: `tasks/residency-arena-growth-spec.md`

## Overview

`PageResidencySession::new` reserves the whole byte budget as one arena
buffer before any page is loaded, and fails when that reservation does not
fit the card. This slice makes the arena grow in 64-slot increments as
pages arrive, copies the old arena into the new one on the GPU, and caps
the page budget at what the card can hold after the session's fixed
allocations and a driver headroom. The image does not change.

## Architecture Decisions

- **One buffer, grown by copy.** wgpu cannot resize a buffer, so growth
  creates a larger one and copies with `copy_buffer_to_buffer` on the
  session's queue. The CPU keeps no copy of resident compact records
  (`CachedPage` stores only ranges), so a GPU-side copy is the only option
  that does not add host memory. The old buffer is dropped after submit;
  wgpu keeps it alive until the copy lands.
- **Free slots are minted, not pre-listed.** `free_slots` holds only slots
  that exist. `grow_arena` pushes the new slot indices and extends
  `region_origins`, then rebuilds the region uniforms once. Growth happens
  before a page takes a slot, inside the load loop, where the budget check
  already lives.
- **The cap is computed once in `new`.** `effective_budget = min(max_bytes,
  working_set - fixed - headroom)`. `fixed` reuses `budget::estimate_session_bytes`
  with one view and no staging slots (the residency session has no staging
  ring), plus the atlas it built. `headroom` is 25 percent of the working
  set. `budget_slots` is derived from `effective_budget`, and `max_bytes`
  checks compare against it from then on.
- **Growth is bounded by bytes, not slots, in the loop.** A page still has
  to pass `self.bytes + slot_bytes <= effective_budget`; growth only
  decides whether a slot exists. This keeps the existing "stop at the first
  page that does not fit" rule intact.
- **Increment 64 slots (72 MB).** Named constant; adjusted after the
  `loadMs` measurement, not before.

## Components

| Component | File | Change |
| --- | --- | --- |
| Cap formula | `crates/render/src/rasterizer/gpu/residency.rs` | `page_geometry_cap(working_set, fixed_bytes) -> u64` as a free function with a unit test |
| Arena growth | `residency.rs` | `ARENA_INCREMENT_SLOTS`, `grow_arena(&mut self) -> Result<(), RenderError>`, `arena_slots` / `budget_slots` fields replace the derived `slot_count` |
| Accessors | `residency.rs` | `arena_bytes()`, `arena_slots()`, `effective_budget_bytes()` |
| Bench | `crates/cli/examples/page_residency_bench.rs` | `arenaBytes`, `arenaSlots`, `effectiveBudgetBytes` in the JSON |
| Tests | `crates/render/tests/gpu.rs` | growth across an increment with byte parity; `u64::MAX` budget clamps; existing one-buffer test gains slot count |
| Docs | `docs/performance-interactive.md`, `tasks/todo.md` | "Arena growth" row at 2048 MB; before/after `loadMs` |

## Order

1. Cap formula + unit test + accessors. Gate: `cargo test -p
   blockscope-render --features gpu --lib residency`; the `u64::MAX`
   GPU test passes; the 512 MB bench row is unchanged.
2. Arena growth. Gate: the 100-page growth test is byte-identical to the
   flat session; the one-buffer test still reports one bind; all GPU
   tests pass.
3. Bench fields + `000001` rows at 512, 1024, 2048 MB + docs.

Steps are sequential: 2 uses `budget_slots` from 1; 3 reads the accessors
from 1 and 2.

## Risks

- **Growth copy lands after a frame's draws.** The copy is submitted on
  the same queue before the frame's encoder, and wgpu preserves submission
  order, so the frame reads the new buffer after the copy. The draw loop
  binds `self.arena`, which is already the new buffer by then.
- **Region uniforms rebuilt on growth.** `region_origins` grows with the
  arena, so the uniform buffer must be rebuilt the frame the arena grows.
  The existing `origins_dirty` path already does this; growth sets it.
- **Headroom too large or small.** 25 percent is from one card. The bench
  prints `effectiveBudgetBytes` so the clamp is visible; the constant is
  named and documented as a single-host measurement.
- **Two residency sessions in one process** each subtract the atlas. The
  second under-uses the card. Not a current use case; recorded in the spec.
- **Stale binary after `.wgsl` edits.** Not applicable: no shader edits.

## Verification

```bash
cargo test -p blockscope-render --features gpu --lib residency
cargo test -p blockscope-render --features gpu --test gpu gpu_page_residency
cargo test -p blockscope-render --features gpu --test gpu
cargo fmt --all --check
cargo clippy --workspace --all-targets --features blockscope-render/gpu,blockscope-cli/gpu -- -D warnings
cargo run --release -p blockscope-cli --features gpu --example page_residency_bench -- \
  D:/vscodeProj/Blockscope/fixtures/private/000001.litematic \
  D:/vscodeProj/Blockscope/fixtures/private/texture/26.2-Fabric.jar 1280 720 4 2048 200
```
