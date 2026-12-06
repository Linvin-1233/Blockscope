# Spec: Residency frame time

Status: implementation authorized by the maintainer's 2026-12-06 request to
start the measured optimization of `000001` and `test-No2/vss.litematic`.

Completed and verified on 2026-12-06. Results and experiment ledger:
`docs/residency-framerate-results.md`.

## Objective

Reduce complete-frame time without changing geometry, textures, transparency,
resolution or visibility correctness. First measure resident draw submission,
overflow drawing and opaque/translucent GPU queue intervals. Retain only changes
whose repeatable benefit exceeds measurement variance.

## Structure and style

Use the existing Rust/wgpu renderer under `crates/render/src/rasterizer/gpu/`,
GPU integration tests under `crates/render/tests/`, and a reproducible profiling
example under `crates/cli/examples/`. Follow rustfmt and existing error handling:

```rust,ignore
let statistics = session.render_frame_no_readback(&options)?;
session.wait_for_gpu()?;
```

## Plan and acceptance

1. Add opt-in residency timestamps using the existing timer and CPU stage
   intervals. Defaults must retain asynchronous surface presentation. Test actual
   GPU results, transparency, repeated frames and timing disabled again.
2. Establish repeated 720p, supersample-one baselines with all RAM geometry
   prepared, bounded GPU residency, five warmup frames and a fixed camera orbit.
   Record frame p50/p95, geometry traffic, complete/missing pages and timings.
3. Address the measured dominant cost, one experiment at a time. Compare image
   output, rerun the identical benchmark, and discard neutral/slower experiments.
4. Record kept and discarded experiments in `docs/residency-framerate-results.md`
   and update `tasks/todo.md`. Keep existing uncommitted work intact.

The measured implementation candidates are reusable compact opaque command
bundles and direct assembly of overflow records in wgpu staging memory. Both
retain diagnostic switches for comparisons. GPU depth-tile reduction was tested
and discarded after repeated complete-frame results were slower.

GPU marker spans include queue starvation and streaming synchronization between
passes; they must not be described as summed GPU shader execution time. No fixed
FPS increase is promised. Approximate LOD, geometry deduplication and new service
protocols are outside this slice.

## Testing and commands

Use real GPU image comparisons for command encoding and depth changes, preserving
all existing tests. Profiling is opt-in and unsupported adapters keep wall timing.

```text
cargo test -p blockscope-render --features gpu --test gpu_residency_translucent
cargo test -p blockscope-render --features gpu
cargo fmt --all --check
cargo clippy --workspace --all-targets --features blockscope-cli/gpu,blockscope-cli/diagnostics -- -D warnings
cargo test --workspace --features blockscope-cli/gpu,blockscope-cli/diagnostics
```

## Boundaries

- Always: preserve complete images, bounded memory and upload backpressure;
  measure the same workloads before and after; explain measurement limits.
- Ask first: approximate distant geometry or remove rendered detail.
- Never: overwrite unrelated work, copy reference code/assets, weaken existing
  correctness assertions or count incomplete previews as complete-frame wins.
