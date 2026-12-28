# Depth band sweep results

Date: 2026-12-06. Host: Windows 11, Ryzen 5 5500, GTX 1650 SUPER.
Scope: `DEPTH_BANDS` in the streamed opaque path, `000001`, 1280x720,
supersample one.
Parameter: `BLOCKSCOPE_RESIDENCY_DEPTH_BANDS` (default 12 in the measured
implementation). Every run used one stream window and the 128 MiB backlog
threshold, 60 samples, GPU timestamps on, and exported a PNG.

This is a historical sweep of the 2026-12-06 implementation, not a current
default-setting recommendation. The source revision and binary hash were not
recorded here.

## Method

`residency_profile` varied the parameter per run. Each processed band required
a depth probe with blocking readback and a queue drain. Fewer bands reduced
synchronization opportunities but also reduced culling opportunities. The
report records both frame time and uploaded bytes.

Frame p50/p95 are wall-clock intervals through GPU completion, including
uploads and internal waits. GPU timestamps were enabled for attribution;
queue intervals are not active shader time and are not interchangeable with
wall-clock frame intervals.

## Sweep, one run per row

| Bands | Frame p50 | Frame p95 | Probes | Probe total | Upload per frame | Bytes rejected | Flushes | Staging |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 2 | 340.6 ms | 353.4 ms | 3 | 20.4 ms | 2.451 GB | 2.64 GB | 221 | 200.0 ms |
| 4 | 285.8 ms | 311.8 ms | 5 | 22.9 ms | 1.802 GB | 3.67 GB | 162 | 158.3 ms |
| 6 | 230.0 ms | 249.9 ms | 7 | 24.6 ms | 1.530 GB | 4.10 GB | 139 | 122.5 ms |
| 8 | 213.5 ms | 240.3 ms | 9 | 27.4 ms | 1.348 GB | 4.41 GB | 124 | 108.2 ms |
| 12 | 192.0 ms | 224.8 ms | 13 | 32.9 ms | 1.061 GB | 4.74 GB | 105 | 91.5 ms |
| **16** | **176.2 ms** | **209.2 ms** | 16 | 36.4 ms | 0.979 GB | 4.83 GB | 104 | 82.7 ms |
| 24 | 207.1 ms | 279.0 ms | 24 | 51.2 ms | 0.916 GB | 4.91 GB | 108 | 88.0 ms |

From 12 to 16 bands, the recorded probe total increased by 3.5 ms while uploads
decreased by 82 MB (an estimated 6.2 ms of copy) and CPU staging decreased by
8.8 ms. From 16 to 24 bands, probe total increased by 14.9 ms while uploads
decreased by only 62 MB (an estimated 4.7 ms). These components do not establish
an additive frame-time model. Sixteen bands had the lowest frame p50 in this
sweep.

## Repeat confirmation, 12 against 16

Three alternating runs each:

| Bands | Frame p50 runs | Median | p95 median | Upload per frame | Probes | Probe total |
| --- | --- | --- | --- | --- | --- | --- |
| 12 | 192.0 / 185.5 / 182.9 ms | 185.5 ms | 225.0 ms | 1,060,599,604 | 13 | 32.9 ms |
| 16 | 176.2 / 176.0 / 210.1 ms | 176.2 ms | 213.9 ms | 978,521,732 | 16 | 36.4 ms |

The median difference is 9.3 ms, about 5% of the frame. The 12-band runs span
9.1 ms; the 16-band runs span 34.1 ms because one run reached 210.1 ms with a
40.8 ms probe total. The deterministic parts are stable: the uploaded bytes are
identical across all three runs of each setting, and 16 bands uploads 82 MB
less.

## Image consistency

| Bands | PNG SHA-256 |
| --- | --- |
| 12, 16, 24 | `2922F58C6D6E613EDB1A1EC529553924B2F85AFD4CA321D36576F13081147613` |
| 2, 4, 6, 8 | `FF91FC1DD15DEBB7D9C2DD460CDE25B5600A1472CAA635044C64CDE9FFC97A58` |

The two captured outputs differed at **one pixel of 921,600, by one channel
level**: at (540, 197) the blue channel was 72 in the 12-band image and 73 in
the 2-band image. The magnitude was consistent with a rounding-level
difference, but this comparison did not identify its cause or prove
conservative culling. The 16-band export was byte-identical to the 12-band
default used in this experiment. These exported-view comparisons did not
validate every frame of the sampled trajectory.

## Limits

- One scene, one resolution, one budget setting, one window size.
- The 16-band advantage rests on three runs per setting and one of the three
  16-band runs was worse than every 12-band run.
- The sweep did not vary the backlog threshold or the window count, which
  interact with the band count.
