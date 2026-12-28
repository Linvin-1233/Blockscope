# Block-level visibility results

Date: 2026-12-06. Host: Windows 11, Ryzen 5 5500, GTX 1650 SUPER.
Scope: sampled block-level visibility in the 2026-12-06 production-session
implementation, measured to estimate the GPU cull and compaction proposal in
`tasks/gpu-cull-compaction-spec.md`.
Spec: `tasks/block-visibility-diagnostic-spec.md`.
Plan: `tasks/block-visibility-diagnostic-plan.md`.

This is a historical diagnostic report. The source revision and binary hash
were not recorded here. Visibility ratios are sampled observations; the cost
projection below is not a measured implementation speedup.

## Method

In the measured implementation, `BLOCKSCOPE_RESIDENCY_BLOCK_VISIBILITY=1`
enabled the diagnostic in
`crates/render/src/rasterizer/gpu/block_visibility.rs`. It did not change
staging, culling or drawing decisions. For each drawn page it counted opaque
quads per block once and cached the table. It then sampled 64 blocks per page
and frame, testing each block cube against the production depth-tile footprint
rule, including the 2-pixel pad and precision error. The resident unit was
tested against the probe taken after the resident opaque draw; each depth band
was tested against the probe taken before that band's draws.

36 cameras: 12 yaw values (0 to 330 degrees in steps of 30) at elevations 10,
30 and 60. 1280x720, supersample one, 128 MiB backlog threshold, one window.
`residency_profile` with `BLOCKSCOPE_PROFILE_SWEEP=1`.

## Per-unit ratio, aggregated over every sampled frame

`quad_ratio` is visible quads over sampled quads; `block_ratio` is visible
blocks over sampled blocks.

| Unit | block ratio | quad ratio | quads removed |
| --- | --- | --- | --- |
| resident | 39.3% | 35.6% | 64.4% |
| band0 | 99.8% | 99.6% | 0.4% |
| band1 | 81.2% | 69.4% | 30.6% |
| band2 | 74.1% | 58.6% | 41.4% |
| band3 | 71.0% | 54.4% | 45.6% |
| band4 | 69.6% | 50.9% | 49.1% |
| band5 | 67.6% | 48.3% | 51.7% |
| band6 | 65.2% | 46.7% | 53.3% |
| band7 | 64.7% | 43.8% | 56.2% |
| band8 | 62.0% | 41.4% | 58.6% |
| band9 | 59.8% | 37.5% | 62.5% |
| band10 | 56.4% | 33.2% | 66.8% |
| band11 | 50.7% | 29.9% | 70.1% |

Streamed bands only: 21,891,817 sampled quads, 13,846,610 visible, **ratio
63.3%, reduction 1.58x**.
Resident only: 7,341,012 sampled quads, 2,612,292 visible, **ratio 35.6%,
reduction 2.81x**.

## Per camera

Whole-frame quad ratio, 36 cameras:

| Elevation | Range | Median |
| --- | --- | --- |
| 10 | 49.8% to 62.9% | 56.9% |
| 30 | 54.1% to 61.4% | 58.3% |
| 60 | 49.2% to 55.4% | 52.8% |

All 36 cameras: minimum 49.2%, median 55.7%, maximum 62.9%. Sampled quads per
frame range from 475,472 to 624,223.

## Measurement cost

Diagnostic CPU time per frame over the 36 measured frames: **p50 15.3 ms, p95
24.9 ms, maximum 51.9 ms**. The diagnostic only read rendering data and did not
change visibility decisions, but its overhead affected the measured frame
interval. Frame time from this run is not an uninstrumented production result.

## Cull and compaction cost estimate

The `cull_probe.rs` measurement used a synthetic mask keeping 20% of blocks and
measured a 5.2x draw reduction. This production-session sample retained 63.3%
of the streamed quads and 35.6% of the resident quads:

| Path | Probe assumption | Production measurement |
| --- | --- | --- |
| Streamed bands | 5.2x | **1.58x** |
| Resident | not modelled | 2.81x |

Assuming draw cost scales with retained quad count, applying the streamed ratio
to the measured 45 ms streamed opaque draw gives about 28.4 ms, a gross saving
of 16.6 ms. Estimated costs were compaction of 11.9M quads (about 1.3 ms) and
12 bands of GPU tile reduction and block testing (about 4.7 ms). Per-quad
page-origin cost was unmeasured. Excluding that unknown cost, the projected net
saving was about 10 ms, roughly 5% of the 197 ms frame. This estimate does not
establish linear scaling or a measured complete-frame improvement.

The resident reduction ratio was larger, but the measured session drew resident
pages first, without a preceding occluder. Its post-draw visibility ratio was
therefore unavailable for culling those same draws. Using it would require
draw reordering or previous-frame tiles, with the staleness trade-off recorded
in the cull specification.

## Limits of this measurement

- A block cube is conservative. A block whose quads occupy a sub-box hides less
  often than its quads would, so a tighter bound could remove more.
- The resident row is measured against tiles taken after the resident draw, so
  it describes occlusion by other resident geometry only.
- Quad counts are record counts over all face groups, not drawn quads; the
  ratios are the quantity of interest.
- Sampling is 64 blocks per page. Per frame that is 475,472 to 624,223 sampled
  quads.
- One scene, one resolution, one budget setting.
