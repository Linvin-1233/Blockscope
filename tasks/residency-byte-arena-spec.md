# Spec: Residency Byte Arena

**Status:** draft for review
**Date:** 2026-12-02
**Parent:** `tasks/interactive-framerate-layers-spec.md`, "Layer 3: Residency".
Follows `tasks/residency-arena-growth-spec.md`.

## Objective

Two costs in `PageResidencySession` come from the same design: a resident
page owns a fixed 1.125 MB slot and its fallback records live in a separate
buffer that is rebuilt from scratch whenever the resident set changes.

- **Fixed slots waste the budget.** `000003` has 256 compact quads per page
  (8 KB) and is charged 1.125 MB; 455 of its 1,952 wanted pages fit in
  512 MB where all of them need 16 MB. `000001` has about 21,000 compact
  quads per page plus 2.4 MB of fallback and is charged 1.125 MB for the
  compact part, so the slot is not its problem, but the fallback is.
- **The fallback rebuild is the load-time peak and the load-time cost.**
  `rebuild_fallback` creates the new fallback buffer before dropping the
  old one, so the fallback exists twice for one submit. On `000001` that
  duplicate is about 1.1 GB and is why the driver headroom had to rise to
  40 percent. It also re-uploads every resident fallback record every time
  one page is added, which is why `loadMs` grows faster than the page
  count.

One arena with size-class allocation fixes both. A page is charged the
bytes it uses, rounded up to a power of two, and its compact and fallback
records live in that one allocation, written once when the page loads.
Nothing is rebuilt when the set changes.

Who benefits: builds with small pages (most real builds) fit many times
more pages in the same budget; builds with heavy fallbacks load without
the peak and without the per-page rebuild.

Success looks like: `000003` holds every wanted page in a 512 MB budget;
`000001` loads to the same resident bytes with a lower peak, so the
headroom can drop; the image is byte-identical at every tested camera; the
frame still binds one vertex buffer for compact pages and one for
fallback records.

## Scope

### Two arenas, one per record kind

- The session owns two `wgpu::Buffer`s with `VERTEX | COPY_SRC | COPY_DST`:
  one for 32-byte compact records, one for 92-byte fallback records. Each
  is bound once per frame with its own stride, as today, so the draw path
  and the shaders do not change.
- **Why two and not one (changed from the first draft).** `CompactQuad` is
  32 B and `GpuQuad` is 92 B; 92 has a factor of 23, so no power-of-two
  class boundary is ever a multiple of 92. A single buffer would need
  every fallback range to start at a 92-aligned offset inside its class,
  which wastes up to 91 B per page and complicates the range math. Two
  buffers cost one extra 64 MB increment on small scenes and remove the
  problem.
- Both records stay page-relative: `CompactQuad` is relative to the page
  origin supplied through the region uniform, and `GpuQuad` carries
  `page_offset` from `instance::page_offset`, so neither record changes.
- `rebuild_fallback` is removed. A page's fallback records are uploaded
  once into their allocation when the page loads.

### Size classes

- Allocations are rounded up to a power of two, `MIN_CLASS_BYTES` (8 KB)
  to `MAX_CLASS_BYTES` (one slot's worth, 1,179,648 B, rounded to 2 MiB).
  Eight classes. Each class has a free list of offsets.
- A page that needs more than `MAX_CLASS_BYTES` is split: compact records
  take one allocation of the largest class they fit, and overflow
  fallback records take further allocations of the largest class. A page
  may own up to four allocations; the draw loop walks them.
- Eviction returns the page's allocations to their class lists. Growth
  mints one allocation of every class per increment so every class has
  stock; an increment is 64 MB.
- **Budget is bytes**, compared against the sum of allocated class sizes
  plus the region uniform bytes. A page is charged its class size, not its
  exact bytes, so the internal fragmentation is visible in
  `resident_bytes`.

### Region uniforms decoupled from offsets

- Each resident page takes one region uniform slot from its own free
  list. The uniform buffer is rebuilt only when a slot is taken or
  returned and the page's origin changes, which is once per load, as
  today. `draw_compact_pages` takes `(uniform_index, Vec<CompactRange>)`
  and `CompactRange::first` stays absolute in the arena.

### Non-goals

- A byte-exact heap with compaction. Size classes have internal
  fragmentation and no external fragmentation; that is the trade.
- Changing `CompactQuad`, `GpuQuad`, or any shader.
- Changing `WORKING_SET_PERCENT`. The driver headroom drops toward 25
  percent as a measurement in this slice, not as a policy change.
- The frame session (`GpuFrameSession`) keeps its region arena; it has no
  residency and no fallback rebuild.

## Commands

```bash
cargo test -p blockscope-render --features gpu --lib residency
cargo test -p blockscope-render --features gpu --test gpu gpu_page_residency
cargo test -p blockscope-render --features gpu --test gpu
cargo fmt --all --check
cargo clippy --workspace --all-targets --features blockscope-render/gpu,blockscope-cli/gpu -- -D warnings
cargo run --release -p blockscope-cli --features gpu --example page_residency_bench -- \
  D:/vscodeProj/Blockscope/fixtures/private/000003.litematic \
  D:/vscodeProj/Blockscope/fixtures/private/texture/26.2-Fabric.jar 1280 720 4 512 200
```

## Project Structure

```
crates/render/src/rasterizer/gpu/residency_alloc.rs  → new: size classes, free lists, growth (pure CPU, unit tested)
crates/render/src/rasterizer/gpu/residency.rs        → use the allocator; remove rebuild_fallback; uniform slots
crates/render/src/rasterizer/gpu/backend.rs          → draw_compact_pages takes uniform indices
crates/render/tests/gpu.rs                           → class rounding, split pages, parity, 000003 all-resident
crates/cli/examples/page_residency_bench.rs          → classBytes histogram, fragmentation, peak
docs/performance-interactive.md                      → "Byte arena" rows for 000001 and 000003
tasks/todo.md
```

## Code Style

Rust, `rustfmt`, 4 spaces, max width 100. `//` comments explain intent.

```rust
// Example: a page's allocation in the arena.
let allocation = self.alloc.alloc(records.compact.len() * 32 + records.fallback.len() * 92)?;
self.queue.write_buffer(&self.arena, allocation.offset, records.bytes());
```

## Testing Strategy

- Unit tests in `residency_alloc.rs`, no device:
  - class rounding: 1 B to 8 KB, 8,193 B to 16 KB, 1,048,577 B to 2 MiB.
  - alloc and free return the same offset; two allocs of one class do not
    overlap; a class with no stock refuses.
  - a page over `MAX_CLASS_BYTES` splits into the expected count.
  - the budget counts class sizes, not request sizes.
- GPU integration tests in `crates/render/tests/gpu.rs`, skipping on
  `BACKEND_UNAVAILABLE`:
  1. `four_page_scene` through the byte arena is byte-identical to the
     flat session (existing parity test, now through the new allocator).
  2. A page with off-grid quads (existing `checkerboard` + billboard
     test) draws both record kinds from one buffer, byte-identical.
  3. `sealed_cavity_scene` at 4x zoom: the occlusion counts from the
     previous slice are unchanged.
  4. A 100-page scattered scene in a 4 MB budget holds every page (8 KB
     each), where the slot design held 3.
  5. Eviction frees the class; the next page of that class reuses the
     offset (checked through `resident_bytes` and a second load).
- Measurement gate: `000003` 512 MB holds all 1,952 wanted pages;
  `000001` 2048 MB loads to the cap with `peakResidentBytes` below the
  previous run's.

## Boundaries

- Always: byte parity at every tested camera; one vertex buffer per
  pipeline per frame; the numbers go in the doc with the command; the
  headroom constant is changed only with a measurement that justifies it.
- Ask first: changing the class range or increment after measurement;
  removing `slot_bytes()` / `slot_quads()` from the public API (tests
  and the bench use them).
- Never: change the image at a given camera; change a record layout or a
  shader; claim a frame-rate change without the bench output.

## Success Criteria

- `000003` textured, 720p, 4x, 512 MB: every wanted page resident
  (`missingPages == 0`). Measured before: 455 of 1,952.
- `000001` textured, 720p, 4x, 2048 MB: loads to the cap with no
  `Out of Memory`, and the load-time peak measured by the bench is lower
  than the 2.2 GB the previous slice needed headroom for.
- The driver headroom is re-measured: if the peak allows, `DRIVER_HEADROOM_PERCENT`
  drops toward 25 with a row that shows the 2048 MB budget still opens.
- Fragmentation is reported: `classBytes` and `residentBytes` in the
  bench, with the ratio for `000001` and `000003`.
- All existing GPU tests pass unchanged in their assertions.

## Open Questions

- **Class range.** 8 KB to 2 MiB in powers of two is eight classes. The
  lower bound fits `000003`'s 8 KB pages exactly and wastes nothing; the
  upper bound is `000001`'s largest page. A scene with 4 KB pages would
  waste half; the bench's histogram will say whether a 4 KB class is
  worth a ninth list.
- **Split pages.** A page over 2 MiB takes several allocations. `000001`'s
  pages are about 3.5 MB (0.7 MB compact plus 2.4 MB fallback), so every
  one of them splits. That is two allocations per page and two extra
  entries in the draw loop. The alternative is a 4 MiB class; it would
  hold `000001` whole and waste 0.7 MB per page, which is 20 percent.
  Default: split, and measure.
- **Headroom.** The 40 percent constant was raised for the fallback
  duplicate this slice removes. Dropping it is a measurement, not a
  given; if the peak without the duplicate is still high, the constant
  stays and the doc says why.
