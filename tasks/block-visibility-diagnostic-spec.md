# Spec: Block-level visibility diagnostic

Status: draft for review. Diagnostic only: no production draw path changes.

## Objective

Measure the real block-level visibility ratio in the production session, so the
GPU cull and compaction estimate in `tasks/gpu-cull-compaction-spec.md` rests
on production data instead of the synthetic 20% mask the probes used. The
deliverable is raw statistics plus the diagnostic's own cost. No decision about
the cull and compaction work is taken here.

## What is measured

For every drawn page, and for a sample of that page's blocks:

- whether the block's 1x1x1 cube is hidden by the current depth tiles, using
  the same conservative footprint rule the page-level probe already uses;
- how many opaque quads the block holds.

Reported per unit, never only as a global average:

| Unit | Tiles used |
| --- | --- |
| Resident pages | the initial probe, taken after the resident opaque draw |
| Each depth band | the probe taken before that band's draws |

Split by resident and streamed geometry, and per band. Reported for several
cameras, not one.

## What does not change

- No draw path change: no compaction, no indirect draw, no new pipeline.
- No staging, residency, budget, band or probe change.
- Nothing is drawn differently; the diagnostic only reads records and tiles and
  spends CPU time.
- The diagnostic is opt-in through `BLOCKSCOPE_RESIDENCY_BLOCK_VISIBILITY=1`
  and is inert without it.

## Method

1. **Per-page block quad counts.** For each page, count the opaque-layer quads
   per block: a compact record counts toward the block of its `origin` in 1/16
   units, a fallback record toward the block of its minimum corner. The table
   is built once per page and cached, so the per-frame cost is projection only.
2. **Sampling.** Per drawn page and frame, sample `BLOCKSCOPE_BLOCK_SAMPLE`
   blocks (default 64) with a deterministic pseudo-random draw seeded by the
   page origin and the frame counter. The quad-weighted ratio over the sample
   is an unbiased estimate of the page's ratio.
3. **Footprint.** The block cube is projected with the same arithmetic the
   page-level probe uses, including its 2-pixel pad and precision error term,
   so the diagnostic's notion of hidden matches production's.
4. **Overhead.** The diagnostic times itself and reports the CPU microseconds
   per frame.

## Success Criteria

- Raw statistics for at least 36 cameras (12 yaw values at three elevations),
  with per-band rows and a resident row.
- Quads sampled, quads in visible blocks, blocks sampled, blocks visible, and
  the ratios, per unit.
- The diagnostic's CPU cost per frame, and a statement of whether it changed
  the frame time.
- The existing GPU suite and strict all-target clippy still pass.
- A run with the diagnostic disabled is byte-identical in image and identical
  in drawn-quad totals.

## Testing Strategy

- A unit test for the block-quad-count table on a synthetic page with known
  record positions.
- A unit test that the block footprint rule and the page footprint rule agree
  on a page-sized cube.
- The existing GPU regressions unchanged.

## Commands

```text
cargo test -p blockscope-render --features gpu --lib block_visibility
cargo test -p blockscope-render --features gpu
cargo fmt --all --check
cargo clippy --workspace --all-targets --features blockscope-cli/gpu,blockscope-cli/diagnostics -- -D warnings
cargo run --release -p blockscope-cli --features gpu --example residency_profile -- \
    fixtures/private/000001.litematic fixtures/private/texture/26.2-Fabric.jar 36 1
```

## Boundaries

- Always: keep the diagnostic opt-in, report its cost, report per unit and per
  camera, and keep the existing tests green.
- Ask first: anything that changes what is drawn, staged or culled.
- Never: introduce compaction or indirect draws, alter the record layouts, or
  present the diagnostic's ratio as a measured frame-time win.

## Open Questions

1. Sample size per page: 64 blocks gives about 161,000 block samples per
   frame. Is that enough, or should the default be larger with the cost
   reported?
2. Should the camera sweep also include a zoomed camera? The probes measured
   at zoom one only.
