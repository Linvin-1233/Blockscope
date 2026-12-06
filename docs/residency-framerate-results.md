# Residency frame-time experiments

Date: 2026-12-06. Host: Windows 11, Ryzen 5 5500, GTX 1650 SUPER.
Scope: complete textured frames for `test-No2/vss.litematic` and `000001`.
Spec: `tasks/residency-framerate-spec.md`.

## Method

The tracked `residency_profile` example prepares all geometry in RAM, settles
initial resident-page growth, warms five frames, and samples a fixed orbit:
`yaw = 45 + 2 * (sample_index % 24)`, elevation 30, sphere fit, 1280x720,
supersample one. Every sample submits a complete frame and waits for GPU
completion. Frame intervals exclude parsing, initial meshing and image exports.
Missing pages must be zero; overflow uploads remain included in frame time.

GPU timing is opt-in because it waits for query results. Marker intervals cover
the GPU queue timeline, including starvation between draws and synchronization
inside overflow processing. They are not sums of active shader execution time.
Timing-disabled runs establish optimization results. The renderer retains its
asynchronous default when presenting through a window.

```powershell
cargo run --release --config 'profile.release.lto=false' --config 'profile.release.codegen-units=16' -p blockscope-cli --features gpu --example residency_profile -- fixtures/private/test-No2/vss.litematic fixtures/private/texture/26.2-Fabric.jar 120 0
# Set BLOCKSCOPE_DIRECT_DRAWS=1 for direct command encoding.
# Set BLOCKSCOPE_BUFFERED_UPLOADS=1 for intermediate geometry batch copies.
# Set BLOCKSCOPE_PROFILE_ZOOM=2 for a cropped camera comparison.
# Use timing=1 (the fourth argument) for GPU queue/CPU stage attribution.
# Substitute fixtures/private/000001.litematic for the stress scene.
```

Measurements used an independent temporary manifest targeting that exact example
and `opt-level=3`, matching the local viewer's release profile. The workspace's
release profile additionally enables LTO; compare both variants with the same
profile. No other viewer was running during these experiments.

## Attribution before optimization

| Scene | Frame p50 / p95 | Resident opaque CPU submission p50 | Opaque overflow CPU interval p50 | GPU opaque / translucent queue p50 | Geometry uploads p50 |
| --- | --- | --- | --- | --- | --- |
| vss, 120 timed samples | 16.924 / 19.517 ms | 9.637 ms | 0 | 13.776 / 0.989 ms | 0 |
| 000001, 60 timed samples | 351.993 / 457.609 ms | 1.451 ms | 273.031 ms | 275.208 / 59.754 ms | 1,060,599,604 bytes |

`vss` has all 4,894 pages resident and draws 1,695,924 quads at the last camera.
`000001` has 223 of 2,744 wanted pages resident at that camera and 8.09 GiB of
prepared RAM geometry. Its opaque overflow interval includes host copies,
uploads, depth probes, drawing and internal GPU waits. Increasing worker meshing
parallelism cannot remove this steady-state cost.

## Compact opaque command reuse

Cache one render bundle with the exact ordered compact draw ranges, arena
buffer, origin bindings and atlas binding. Camera uniforms continue to update;
changing visible ranges or bindings invalidates commands. Cache uploads release
old command/resource references before arena growth. A plan must match twice
before a bundle is built, avoiding compilation during continual cache churn.
Translucent draw order stays identical.
The cache uses wgpu's existing
[reusable render bundles](https://docs.rs/wgpu/30.0.2/wgpu/struct.RenderBundle.html).

Alternating independent processes, 120 samples each, GPU timing disabled:

| Run | Direct p50 / p95 | Bundle p50 / p95 |
| --- | --- | --- |
| 1 | 16.147 / 18.764 ms | 13.670 / 18.327 ms |
| 2 | 16.063 / 18.595 ms | 13.211 / 16.906 ms |

The median reduction is 15.3-17.8%, exceeding the direct-run variation. All runs
have zero missing pages/uploads and identical final geometry counts. This is a
GPU-completion benchmark, not display refresh or input-to-photon latency.

The cropped `zoom=2` camera also improves (same alternating 120-sample method):

| Run | Direct p50 / p95 | Bundle p50 / p95 |
| --- | --- | --- |
| 1 | 22.138 / 26.952 ms | 18.373 / 22.013 ms |
| 2 | 21.743 / 24.402 ms | 18.245 / 21.963 ms |

Median reductions are 17.0% and 16.1%. Both variants still have all 4,894 pages
resident, zero uploads/missing pages and 1,695,924 final quads. Zoom increases
pixel work even though this fixture's conservative drawable-page set is the same.

Separate image-only runs at zoom two/yaw 45 export byte-identical PNGs through
direct draws and bundles: SHA-256
`C79E0F9B9E366942C2B16A9801F8BB6494177EFE04C9EF91790D959517EE8233`.
Their timings are not included in the performance tables.

The rebuilt actual viewer, `vss --zoom 2 --benchmark 120`, reports GPU-surface
presentation-call intervals of 15.049 / 18.795 ms p50/p95, with the same complete
resident set and zero uploads. Stage medians: acquisition 50 us, render submission
14,501 us, blit/presentation 407 us. These intervals omit explicit GPU-completion
waiting and physical scanout; compare them separately from the tables above.

## Discarded depth reduction

An experiment reduced each 8x8 depth tile on the GPU and read back only its
maximum, shrinking the 720p payload from 3,686,400 to 57,600 bytes per probe.
Tests covered clear holes, partial edge tiles and repeated mapping. The real
stress-scene PNG stayed byte-identical (SHA-256
`0CAFA8AF4B300D21D5CBF5FC125A90F90F4F59D4A30E8DFAD1AE9CC608DCF050`).

Alternating independent `000001` processes, 60 samples each, timing disabled:

| Run | CPU reduction p50 / p95 | GPU reduction p50 / p95 |
| --- | --- | --- |
| 1 | 326.035 / 365.459 ms | 334.014 / 427.196 ms |
| 2 | 325.158 / 364.696 ms | 331.593 / 367.174 ms |

All four runs drew 20,149,455 quads at the final camera, retained 223 pages and
uploaded a median 1,060,599,604 bytes per frame. Both modes reserved the same
115,200 bytes for the probe buffers, avoiding an admission-budget difference.
The smaller payload did not improve complete-frame time. The GPU reduction,
its API, shader, buffers and experiment-only tests were removed. Production
keeps the original CPU depth reduction.

An earlier 24-sample GPU reduction run overlapped a development build; its
408.130 ms median was excluded. The isolated 120-sample 313.934 ms run used a
different sample count/cache trajectory from that preliminary baseline and
does not establish an improvement. Only the paired rows above decide the result.

## Experiment ledger

| Experiment | Evidence | Verdict |
| --- | --- | --- |
| Reuse compact opaque commands | vss medians 16.063-16.147 to 13.211-13.670 ms; identical geometry | Keep |
| Reduce depth tiles on GPU before readback | 325.158-326.035 to 331.593-334.014 ms despite 64x smaller depth payload | Discarded |
| Assemble streamed records directly in wgpu staging | 338.786-363.353 to 196.963-207.031 ms; identical upload bytes, draw counts and PNGs | Keep |
| Expand quads through a shared six-index buffer | vss GPU frame 11.528 to 11.483 ms; wall median 13.223 to 13.068 ms across five pairs, with unstable p95; exact PNGs | Discarded: GPU gain within noise |

The direct staging experiment keeps references to the already encoded record
slices until a transfer batch is full. It then writes those slices directly into
`Queue::write_buffer_with`'s write-only view, dropping the view before submitting
the draw. It removes the intermediate byte-vector allocation/copy without
changing draw order, record format, transfer size or the four-window staging
backlog limit. The buffered path remains available for diagnostic comparisons.
The staging-view lifetime and submission order follow the
[wgpu 30 queue contract](https://docs.rs/wgpu/30.0.2/wgpu/struct.Queue.html#method.write_buffer_with).

Alternating independent `000001` processes, 60 samples each, timing disabled
(execution order: staging 1, buffered 1, staging 2, buffered 2):

| Run | Buffered p50 / p95 | Direct staging p50 / p95 |
| --- | --- | --- |
| 1 | 363.353 / 401.998 ms | 207.031 / 257.051 ms |
| 2 | 338.786 / 399.694 ms | 196.963 / 254.741 ms |

The paired median reductions are 43.0% and 41.9%, exceeding run variation.
Every run reports zero missing pages, 223 resident / 2,744 wanted pages,
20,149,455 quads at the final camera and a median 1,060,599,604 uploaded bytes.
The second staging run and both buffered runs exported byte-identical PNGs:
SHA-256 `2922F58C6D6E613EDB1A1EC529553924B2F85AFD4CA321D36576F13081147613`.
The first staging run did not export a PNG; the synthetic regression covers
bitwise image equality at four cameras across both upload modes.

## Discarded indexed quad expansion

A shared `0,1,2,0,2,3` index buffer can express each quad with four vertices
instead of six non-indexed vertices. The compact and full-record shaders must
then use the index as the corner number directly; applying their existing
`0..5` corner remap to the six indices drops one triangle and fails image
parity. With that correction, both scenes exported byte-identical PNGs to the
non-indexed path.

The correct version did not produce a repeatable complete-frame win. Five
alternating `vss` pairs at 120-240 samples gave wall medians of 13.059-13.985 ms
non-indexed and 12.373-13.597 ms indexed (pair medians 13.223 and 13.068 ms),
while p95 ranged from 16.155 to 18.233 ms and from 15.776 to 25.783 ms
respectively. GPU timestamp attribution was effectively flat: opaque
10.347 to 10.267 ms and complete GPU frame 11.528 to 11.483 ms. On `000001`,
one 20-sample pair improved 203.872 to 200.523 ms with the same 223 resident
pages, 19,089,760 quads and 1,096,394,040 uploaded bytes. That is not enough
evidence for a bandwidth-bound scene, and the added index state and shader
changes are not justified. The experiment was reverted; the measurements and
PNGs remain in the session's temporary directory.

## Remaining geometry cost

Direct staging does not compress the scene or remove the host-to-device transfer:
`000001` still uploads roughly 1 GiB per complete frame. The next large gain
requires less transferred/submitted geometry, rather than repeating display-path
or background-meshing changes. Candidate investigations must measure coverage
and encoding/decoding cost as well as byte savings:

- Share exact model geometry where actual duplicate rates justify it. The older
  state-instancing attempt increased GPU time by 6-9x and did not make textured
  `000001` fit, so reuse alone is not proof of faster drawing. Off-grid models
  need exact positions, UVs, per-instance lighting and neighbor-dependent shapes.
- Test conservative visibility at a smaller unit than the existing 16-block
  page. The current full-wall graph finds zero wall pages on this fixture;
  repeating that graph with different traversal code cannot solve its traffic.
- Treat approximate distant representations as a separate fidelity decision.
  They are not part of the complete-detail measurements in this report.

## Verification

Focused GPU regression tests pass for timing enable/disable, repeated complete
images, compact command reuse across camera/cache changes, and direct staging
across compact/fallback, opaque/translucent and split-transfer batches. A deliberate
zero-vertex bundle mutation fails the image test and was restored.

- GPU + diagnostics workspace suite: 1,195 passed, zero failed, 13 existing
  ignored tests. Existing private attribution assertions and CPU goldens remain.
- Strict workspace all-target clippy with the same GPU/diagnostics features.
- Workspace format check and CPU-only render crate check.
- Local viewer release build against the updated engine.
- Actual GPU-surface window benchmark and PNG export at `vss --zoom 2`.

The previously documented default `cost_attribution` example feature-gating issue
is unchanged; this is not a claim that the unmodified `cargo xtask check` passes.
