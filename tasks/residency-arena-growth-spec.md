# Spec: Residency Arena Grows on Demand

**Status:** draft for review
**Date:** 2026-12-02
**Parent:** `tasks/interactive-framerate-layers-spec.md`, "Layer 3: Residency".
Follows `tasks/residency-occlusion-requests-spec.md`.

## Objective

`PageResidencySession::new` allocates the arena at the full byte budget
divided by the slot size, before any page is loaded. On `000001` textured
at 1024 MB that is a 1024 MB buffer for 304 pages that use 342 MB of it;
at 1536 MB and 2048 MB the allocation itself fails with `Out of Memory`
because the arena, the atlas, and the targets no longer fit the 4 GB card's
2.36 GB working set. Raising the budget cannot help while the arena
reserves it up front.

Two things change. The arena grows in fixed increments as pages are
loaded, so the session's VRAM tracks what is resident. And the page budget
is capped by the card's working set, not only by the caller's `max_bytes`,
so a budget above what the card can hold loads until the card is full
instead of failing before the first frame.

Who benefits: every residency session on a card whose working set is close
to the budget, and any deployment that raises the page budget to hold more
pages.

Success looks like: a 2048 MB budget opens on the 4 GB card and loads
until the resident bytes reach the working-set cap; the image is
byte-identical to the current session at every tested camera; the arena is
still one buffer and the frame still binds it once.

## Scope

### Arena growth

- Allocate the arena at `min(effective_budget, ARENA_INCREMENT_BYTES)` on
  `new`, where an increment is 64 slots. Grow by one increment when a page
  needs a slot and no free slot exists while `arena_slots < budget_slots`.
- Grow by creating the larger buffer and copying the old one into it with
  `copy_buffer_to_buffer` on the frame's queue, so the CPU keeps no copy
  of resident compact records. The old buffer is dropped after the copy is
  submitted; wgpu keeps it alive until the copy completes.
- Free slots are minted when the arena grows, so `free_slots` no longer
  lists slots that do not exist yet. Slot indices stay dense and
  `region_origins` grows with the arena.
- Expose `arena_bytes()` and `arena_slots()` on `PageResidencySession`
  for the bench and the tests.
- The `max_bytes` check against `self.bytes` is unchanged: a page is still
  charged a full slot.

### Working-set cap

- `effective_budget = min(max_bytes, page_geometry_cap)` where
  `page_geometry_cap` is what the card can hold for page geometry after
  the session's fixed allocations:
  `page_geometry_cap = working_set_bytes.saturating_sub(session_fixed_bytes)`
  and `session_fixed_bytes` is `budget::estimate_session_bytes` at the
  session's size and atlas plus a driver headroom of
  `DRIVER_HEADROOM_PERCENT` (40) of the working set.
- The steady-state floor: 1024 MB of pages plus a 256 MB atlas runs on the
  2.36 GB working set; 1536 MB plus 256 MB fails. The usable range is
  between 1.3 and 1.8 GB, 55 to 75 percent of the working set.
- **Headroom is 40, not 25 (changed during implementation).** A 25 percent
  headroom put the cap at 1,768 MB and the 2048 MB budget still failed at
  1,723 MB resident. `BLOCKSCOPE_RESIDENCY_TRACE` showed the failure is
  the load-time peak: `rebuild_fallback` holds the new and old fallback
  buffers for one submit, and on `000001` the fallback is two thirds of the
  resident bytes, so the duplicate is about 1.1 GB. Forty percent keeps
  the steady state near 60 percent and leaves room for the duplicate. It
  can drop toward 25 once the fallback uploads incrementally.
- `new` no longer fails when the effective budget is below `max_bytes`;
  it clamps. It still fails when the effective budget cannot hold one
  slot.
- Report `effective_budget_bytes()` and `requested_budget_bytes()` so the
  bench and the admission diagnostics show the clamp.

### Non-goals

- Variable slot sizes. Separate slice; this one keeps the slot fixed.
- Incremental fallback upload. Separate slice; `rebuild_fallback` is
  unchanged.
- Multiple arena buffers or a free-list allocator with compaction. One
  buffer, one bind, dense slots.
- Changing `WORKING_SET_PERCENT` or the slot size.

## Commands

```bash
cargo test -p blockscope-render --features gpu --test gpu gpu_page_residency
cargo test -p blockscope-render --features gpu --test gpu
cargo fmt --all --check
cargo clippy --workspace --all-targets --features blockscope-render/gpu,blockscope-cli/gpu -- -D warnings
cargo run --release -p blockscope-cli --features gpu --example page_residency_bench -- \
  D:/vscodeProj/Blockscope/fixtures/private/000001.litematic \
  D:/vscodeProj/Blockscope/fixtures/private/texture/26.2-Fabric.jar 1280 720 4 2048 200
```

## Project Structure

```
crates/render/src/rasterizer/gpu/resency.rs   → arena allocation, grow_arena, accessors
crates/render/tests/gpu.rs                    → growth test, byte parity after growth
crates/cli/examples/page_residency_bench.rs   → arenaBytes / arenaSlots in the JSON
docs/performance-interactive.md               → "Arena growth" subsection with the 2048 MB row
tasks/todo.md                                 → tick the slice, record what was measured
```

## Code Style

Rust, `rustfmt`, 4 spaces, max width 100. `//` comments explain intent.

```rust
// Example: the growth rule inside the slot allocation.
if self.free_slots.is_empty() && self.arena_slots < self.budget_slots {
    self.grow_arena()?;
}
let Some(slot) = self.free_slots.pop() else {
    break;
};
```

## Testing Strategy

- GPU integration tests in `crates/render/tests/gpu.rs`, skipping on
  `BACKEND_UNAVAILABLE`:
  1. A session with a budget of 4 slots opens with an arena of
     `min(4, 64)` slots and `arena_slots() == 4`; a session with a budget
     of 200 slots opens with 64.
  2. Load 100 pages into a 200-slot budget (a scene of 100 separated
     single-block regions). After convergence `arena_slots() == 128`,
     `resident_pages() == 100`, and the image is byte-identical to the
     flat `GpuFrameSession::new` render at the same camera.
  3. The existing `gpu_page_residency_arena_is_one_buffer` still holds:
     one arena buffer, one bind.
  4. A budget of `u64::MAX` opens; `effective_budget_bytes()` equals the
     page geometry cap and is below `u64::MAX`. A budget below the cap is
     returned unchanged.
- Unit test for the cap formula in `residency.rs`: with a working set of
  2 GB, fixed bytes of 300 MB, the cap is `2 GB - 300 MB - 512 MB`.
- The `000001` 2048 MB bench row is the measurement gate.

## Boundaries

- Always: byte parity against the flat session at every tested camera; one
  arena buffer; the copy happens on the GPU, not through a CPU copy of
  resident records; the numbers go in the doc with the command.
- Ask first: changing the increment size or the driver headroom after
  measurement; changing `WORKING_SET_PERCENT`.
- Never: change the image at a given camera; pre-allocate more than one
  increment on `new`; let `effective_budget` exceed the working-set cap;
  claim a frame-rate change without the bench output.

## Success Criteria

- A 2048 MB budget opens on the 4 GB card. **Met:** it loads 416 pages to
  1,468 MB resident under a 1,403 MB cap; `arenaBytes` is 504 MB, a
  multiple of the 72 MB increment near `416 arena pages * 1.125 MB`.
- The 512 MB and 1024 MB rows are byte-identical to the current session
  and report the same `residentPages` and `steadyP50Ms` within noise; their
  `effectiveBudgetBytes` equals the requested budget because both are
  below the cap. **Met:** 152 and 304 pages; p50 30 and 42 ms (the 1024 MB
  row is faster than before, consistent with a 360 MB arena instead of
  1024 MB); both report `effectiveBudgetBytes == requestedBudgetBytes`.
- All existing GPU tests pass unchanged except
  `gpu_page_residency_arena_is_one_buffer`, which gains the slot-count
  assertion. **Met:** 45 GPU tests pass, 0 skipped.

## Open Questions

- Increment size. 64 slots (72 MB) was a first value and stayed: the
  growth copies did not show in `loadMs` against the fallback rebuild
  cost. Revisit only if a scene with no fallback shows a copy per frame.
- Driver headroom. 40 percent covers the load-time duplicate of the
  fallback buffer on one card. It should drop toward 25 once
  `rebuild_fallback` uploads incrementally, and it should become a range
  once a second card is measured.
- The residency session does not share the atlas cache accounting with
  `GpuRenderSession`; the cap subtracts the atlas it built, which is the
  one it will use. Two residency sessions in one process would each
  subtract it, so the second would under-use the card. Acceptable for
  now; noted for the engine session work.
