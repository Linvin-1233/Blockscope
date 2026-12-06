# Spec: GPU cull and compaction for the drawn set

Status: draft for review. No production code is authorized by this document.

## Objective

Reduce the complete-frame time of `000001` by drawing fewer quads, without
changing the image, the resolution, the transparency or the staging decisions.
The conservative variant keeps the existing 13 CPU depth probes (they decide
which pages the host stages) and adds a GPU-side pass that culls the drawn
geometry at block granularity and compacts the survivors into one contiguous
buffer consumed by an indirect draw.

Measured basis, all opt-in probes under `crates/render/src/rasterizer/gpu/`,
none of which touches a production draw path:

| Measurement | Result |
| --- | --- |
| Draw call cost (`draw_call_probe.rs`) | 0.077 us plain, 0.204 us with a per-draw dynamic offset |
| Block granularity's 2,144,890 draws | 165-438 ms GPU, 187-459 ms CPU, against about 76 ms of drawing |
| Compaction of 20,149,455 quads into 4,030,464 (`cull_probe.rs`) | 2.12 ms GPU |
| Indirect draw of 4,030,464 against a direct draw of 20,149,455 | 4.80 ms against 24.96 ms, synthetic shader |
| Depth tile reduction, 1280x720 to 14,400 tiles (`occlusion_probe.rs`) | 203 us GPU |
| Block visibility test, 4,920 blocks | 188 us GPU, verified against a Rust mirror |
| Per-frame costs today | copy about 86 ms, draw about 76 ms, probes about 39 ms |

The probes' draw ratio is 5.2x. Applying it to the production draw gives about
14.6 ms, so the conservative variant is estimated at 197 ms to about 138 ms.
That estimate is not a commitment; see Open Questions.

## What changes and what does not

Changes:

- A compute pass reduces the opaque depth target to 8x8 farthest-depth tiles on
  the GPU, once per culling unit.
- A compute pass tests the culling unit's blocks against those tiles.
- A compute pass compacts the visible blocks' quads into a contiguous buffer
  and writes the indirect arguments.
- The opaque draw of that unit becomes one indirect draw per record class.

Does not change:

- The 13 CPU depth probes, the band structure, the staging decisions, the page
  budget, the host cache and the RAM geometry path.
- The translucent pass.
- The record layouts in the arenas.

## Structural constraints found while designing

1. **Streamed records are not retained.** The stream buffer is an 8 MiB window
   reused per flush, so compaction cannot run once over a frame's 20.1M quads.
   It has to run per culling unit, and the culling unit has to be larger than
   one window or the per-unit overhead dominates: 105 windows times the
   0.39 ms reduce-and-test pair is about 41 ms, which is more than the win.
2. **A frame-sized compacted buffer competes with residency.** 20.1M quads at
   32 bytes is 645 MB and at 36 bytes is 725 MB, against a 1.35 GiB page
   budget. Sizing the compacted buffer for the worst case would cut resident
   pages and raise the streamed bytes.
3. **Compacted quads need their page origin.** The compact draw takes the page
   origin from a per-page dynamic uniform offset, which a single compacted
   buffer cannot provide. Each compacted quad must carry the origin, or an
   index into a page-origin table. The cost of that is unmeasured.
4. **Fallback records are 92 bytes and are 80% of the bytes.** Their
   compaction and draw cost differs from the 32-byte compact records the probes
   measured.
5. **The 5.2x draw ratio came from a synthetic mask** keeping 20% of blocks.
   The real block-level visibility ratio in production is unmeasured.

## Proposed pipeline per culling unit

1. Stage the unit's records (existing path).
2. Reduce the current opaque depth to tiles (compute, 203 us measured at 720p).
3. Test the unit's blocks against the tiles (compute, 188 us for 4,920 blocks).
4. Compact the visible blocks' quads per record class into a bounded buffer and
   write the indirect arguments (compute, about 0.11 ms per million quads).
5. One indirect draw per record class.
6. Reduce depth again before the next unit.

Steps 2 to 6 stay on the GPU, so the CPU keeps staging ahead and no wait is
added.

## Open Questions

1. **Culling unit.** One depth band (12 today, up to about 65 MB of records) is
   the natural unit: 12 units times 0.39 ms is 4.7 ms of overhead. A band-sized
   stream buffer is needed, which is the batching knob already measured.
   Alternatively a coarser unit (several bands) with a larger buffer. Which one?
2. **Resident geometry.** Resident pages are drawn from the arenas with dynamic
   offsets and are about 8.2M of the 20.1M drawn quads. Do they stay on the
   current path (only streamed geometry is compacted), or are they compacted
   too at an extra copy cost?
3. **Page origin in compacted records.** Three `i16` per quad (6 bytes, 36-byte
   record) or a `u16` page index with a vertex-stage table lookup? The second
   reads less memory; the first avoids a second binding. Unmeasured.
4. **Real visibility ratio.** Should the first implementation task be a
   measurement of the production block-level ratio (real depth tiles, real
   geometry) before any draw path changes? The 5.2x the estimate rests on is
   synthetic.
5. **Compacted buffer size.** Bounded per unit (band-sized) or worst-case
   frame-sized with a reduced page budget?

## Success Criteria

- Byte-identical images against the current path on every existing GPU
  regression camera, plus new cameras that exercise partial visibility.
- Complete-frame p50 on `000001` at 1280x720, supersample one, at or below
  160 ms with the 128 MiB backlog threshold, measured the same way as
  `docs/residency-framerate-results.md` (five warm-up frames, 60 samples,
  alternating independent processes).
- Zero missing pages and identical drawn-quad totals for the resident path.
- No increase in the effective page budget's peak device memory beyond a
  documented, bounded amount.
- The opt-in switches for the probes and the segments remain diagnostic only.

## Testing Strategy

- GPU image-parity tests in `crates/render/tests/`, following the existing
  residency regressions: same scenes, same cameras, byte-identical output.
- A test that a deliberately wrong visibility mask changes the image, so a
  no-op culling pass cannot pass the parity test.
- Unit tests for the tile reduction and the block test against Rust mirrors,
  as the probes already do.
- Strict workspace clippy with the GPU and diagnostics features, and the
  workspace format check.

## Commands

```text
cargo test -p blockscope-render --features gpu --test gpu_residency_translucent
cargo test -p blockscope-render --features gpu
cargo fmt --all --check
cargo clippy --workspace --all-targets --features blockscope-cli/gpu,blockscope-cli/diagnostics -- -D warnings
cargo test --workspace --features blockscope-cli/gpu,blockscope-cli/diagnostics
```

## Boundaries

- Always: preserve complete images, bounded memory and upload backpressure;
  measure the same workload before and after; keep the probes opt-in.
- Ask first: any change to the page budget, the record layouts, the band
  structure or the 13 CPU probes; approximate geometry; removing rendered
  detail.
- Never: overwrite unrelated work, copy reference code or assets, weaken
  existing correctness assertions, or count an incomplete preview as a
  complete-frame win.

## Project Structure

- `crates/render/src/rasterizer/gpu/` — the session, the stream buffer, the
  draw paths, and the opt-in probes.
- `crates/render/tests/` — GPU integration and parity tests.
- `crates/cli/examples/residency_profile.rs` — the frame benchmark.
- `tasks/` — this spec, the plan, and `todo.md`.
- `docs/` — measured results.
