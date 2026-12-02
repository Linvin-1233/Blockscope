# Plan: Residency Byte Arena

Spec: `tasks/residency-byte-arena-spec.md`

## Overview

Replace the fixed 1.125 MB slot and the rebuilt fallback buffer with
size-class allocation over two byte arenas that grow on demand: one for
32-byte compact records, one for 92-byte fallback records. A page is
charged the class size its records round up to, its records are written
once when it loads, and eviction returns its classes. `rebuild_fallback`
is removed.

## Architecture Decisions

- **Two arenas, not one.** `CompactQuad` is 32 B and `GpuQuad` is 92 B;
  92 has a factor of 23, so no power-of-two class boundary is ever a
  multiple of 92. One buffer would need every fallback range to start at
  a 92-aligned offset inside its class, which wastes up to 91 B per page
  and complicates the range math. Two buffers, one per stride, each bound
  once per frame as today, remove the alignment problem at the cost of one
  extra 64 MB increment on small scenes. The record layouts and shaders do
  not change.
- **Size classes in `residency_alloc.rs`.** `ByteArena` owns a `wgpu::Buffer`,
  the record stride, a class table (8 KB to 2 MiB, powers of two), and a
  free list of class offsets per class. `alloc(bytes) -> Option<Allocation>`
  picks the smallest class that fits and pops a free offset. `free(offset)`
  pushes it back. `grow(max_bytes)` creates a larger buffer, copies on the
  GPU, and mints one allocation of every class per 64 MB increment. Pure
  CPU logic apart from the buffer, so the class math is unit tested
  without a device.
- **Pages own up to four allocations per arena.** A page's compact records
  over 2 MiB take several largest-class allocations; the same for
  fallback records. `CachedPage` stores `Vec<Allocation>` per kind and
  its ranges are rewritten as absolute `(first, count)` per allocation at
  draw time. `000001` pages are 0.7 MB compact (one class) and 2.4 MB
  fallback (two classes), so two fallback draws per page.
- **Region uniform slots decoupled from arena offsets.** Each resident page
  takes one uniform slot from a free list. `draw_compact_pages` takes
  `(uniform_index, Vec<CompactRange>)`; `CompactRange::first` is the
  instance index `alloc.offset / 32 + range.first`. Fallback records carry
  `page_offset` and need no uniform, as today.
- **Budget in bytes.** `self.bytes` is the sum of allocated class sizes in
  both arenas. `resident_bytes()` therefore reports the charged bytes, and
  the exact record bytes are reported separately as `record_bytes()` so
  fragmentation is the difference.
- **Headroom is re-measured, not assumed.** After the fallback duplicate is
  gone the 2048 MB `000001` row is run at 40, 32, and 25 percent; the
  constant drops only if the lowest still opens, and the row says which.

## Components

| Component | File | Change |
| --- | --- | --- |
| `ByteArena` | `crates/render/src/rasterizer/gpu/residency_alloc.rs` (new) | class table, free lists, `alloc`, `free`, `grow`, `bytes`, `record_bytes`; unit tests |
| Session | `residency.rs` | two `ByteArena`s replace `arena` + `fallback_buffer`; `CachedPage` holds allocations; uniform slot free list; `rebuild_fallback` removed |
| Draw | `backend.rs` | `draw_compact_pages` takes `&[(usize, Vec<CompactRange>)]` where the `usize` is the uniform index (today it is the slot; same type, new meaning, doc comment) |
| Tests | `crates/render/tests/gpu.rs` | class rounding in the unit module; scattered 100-page scene fits a 4 MB budget; parity tests unchanged in their assertions |
| Bench | `crates/cli/examples/page_residency_bench.rs` | `recordBytes`, `classBytes`, fragmentation ratio, per-arena bytes |
| Docs | `docs/performance-interactive.md`, `tasks/todo.md` | "Byte arena" rows; headroom decision |

## Order

1. `residency_alloc.rs` with unit tests. Gate: `cargo test -p
   blockscope-render --features gpu --lib residency_alloc`; nothing else
   changes.
2. Session on the compact arena only; fallback stays as it is. Gate: all
   GPU tests pass byte-identically; `000003` bench holds every wanted
   page (its fallback is empty, so the compact arena alone proves the
   class math on a real scene).
3. Fallback onto its own arena; remove `rebuild_fallback`. Gate: the
   off-grid parity tests pass; `000001` loads with the trace showing no
   duplicate; bench `loadMs` drops.
4. Headroom measurement at 40 / 32 / 25 percent; bench fields; docs.

Steps are sequential. Step 2 is the one that changes `draw_compact_pages`
callers; step 3 is the one that changes the fallback path. Keeping them
apart means a parity failure is attributable.

## Risks

- **Instance index vs byte offset.** `CompactRange::first` is an instance
  index today because slots are `SLOT_QUADS` records. With classes the
  allocation offset is a byte offset; the draw loop divides by the stride.
  A unit test pins `offset % stride == 0` for every allocation.
- **Class exhaustion.** Growth mints one allocation of every class per
  increment. A scene of only 8 KB pages gets 8 classes x 64 MB of stock
  per increment but uses one; the other seven classes are reserved and
  unallocated, so the budget counts them. Mitigation: growth mints classes
  in proportion to the page size histogram seen so far (first increment
  is uniform); recorded as a follow-up if `000003` shows waste.
- **Split pages and draw count.** `000001` gets two fallback draws per
  page instead of one range. 416 pages x 2 = 832 draws per frame; the
  current count is 416 x visible groups. Measured by the bench.
- **Public API.** `slot_bytes()` and `slot_quads()` lose their meaning.
   They are kept as deprecated aliases for `MAX_CLASS_BYTES` and
   `MAX_CLASS_BYTES / 32` in this slice so tests and the bench keep
   compiling; removal is a follow-up.
- **Stale binary after `.wgsl` edits.** Not applicable: no shader edits.

## Verification

```bash
cargo test -p blockscope-render --features gpu --lib residency_alloc
cargo test -p blockscope-render --features gpu --test gpu gpu_page_residency
cargo test -p blockscope-render --features gpu --test gpu
cargo fmt --all --check
cargo clippy --workspace --all-targets --features blockscope-render/gpu,blockscope-cli/gpu -- -D warnings
cargo run --release -p blockscope-cli --features gpu --example page_residency_bench -- \
  D:/vscodeProj/Blockscope/fixtures/private/000003.litematic \
  D:/vscodeProj/Blockscope/fixtures/private/texture/26.2-Fabric.jar 1280 720 4 512 200
cargo run --release -p blockscope-cli --features gpu --example page_residency_bench -- \
  D:/vscodeProj/Blockscope/fixtures/private/000001.litematic \
  D:/vscodeProj/Blockscope/fixtures/private/texture/26.2-Fabric.jar 1280 720 4 2048 200
```
