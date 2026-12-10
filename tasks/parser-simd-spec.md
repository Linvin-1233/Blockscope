# Spec: Litematica parser SIMD

## Objective

Measure and, only where profitable, accelerate the existing Litematica parsing
pipeline with SIMD. Target the two contiguous-data paths identified in the
current implementation:

1. NBT big-endian `IntArray` and `LongArray` conversion.
2. Litematica packed `BlockStates` palette-index validation.

The public container and Scene IR remain unchanged. This task does not add a
Sponge parser: no Sponge implementation currently exists in this repository.
The shared NBT fast path is available to a future Sponge parser, but Sponge
compatibility is not claimed by this work.

## Assumptions

- Optimization applies to the existing Litematica and shared NBT code only.
- The first explicit target is x86_64 AVX2, selected at runtime. Other targets
  and CPUs without AVX2 retain a correct scalar implementation.
- Ordinary builds must not require `RUSTFLAGS=-C target-cpu=native`.
- Parsing, validation, diagnostics, resource limits, and scene statistics must
  retain their existing semantics.
- The unrelated material-sign regression in
  `out/perf-release-compare-20261208/4k-cpu/investigation.txt` is not changed.
- Existing uncommitted entity, CLI, documentation, and task edits are user work
  and will not be reverted or overwritten.

## Tech Stack

Rust 1.100 minimum, Cargo workspace, stable `std::arch` intrinsics behind
`is_x86_feature_detected!("avx2")`, with safe scalar fallback. No new runtime
or benchmark dependency is anticipated; benchmark timing uses `std::time` and
`std::hint::black_box`.

## Commands

Baseline and optimized measurements use the same command, input, warmup, sample
count, `DecodeLimits`, and `LitematicLimits`. Timed parser benchmarks are
private `#[cfg(test)]` unit-test modules containing ignored tests, not public
examples or APIs:

```powershell
# NBT arrays: current scalar bulk conversion.
cargo test --release -p blockscope-nbt --lib parser_bench_array_decode -- --ignored --nocapture --test-threads=1
# Packed indices: current scalar validation.
cargo test --release -p blockscope-scene --lib parser_bench_indices -- --ignored --nocapture --test-threads=1
# End to end: production automatic dispatch over parse_bytes + into_scene.
cargo test --release -p blockscope-core --lib parser_bench::end_to_end -- --ignored --nocapture --test-threads=1
cargo test -p blockscope-nbt
cargo test -p blockscope-scene
cargo test -p blockscope-core
cargo test --workspace
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
```

Non-x86 compilation is a separate gate from forced-scalar runtime tests. Install
the standard-library target once if necessary, then check all affected library
crates without linking or executing them:

```powershell
rustup target add aarch64-unknown-linux-gnu
cargo check -p blockscope-nbt -p blockscope-scene -p blockscope-core --target aarch64-unknown-linux-gnu
```

Benchmark commands run serially, never alongside another render or build. Each
benchmark uses at least 3 untimed warmup iterations and 15 measured iterations;
backend order alternates between pairs to reduce thermal and order bias. The
host CPU model, exact command, input identity/size, sample count, medians,
ranges, and verdict are recorded. The full workspace gate may report
pre-existing failures separately; they must not be attributed to this change
without a baseline comparison.

## Project Structure

- `crates/nbt/src/decode.rs`: bounded NBT array reads and scalar/SIMD dispatch.
- `crates/nbt/src/`: a small internal endian-conversion module only if it keeps
  decoder code clear.
- `crates/scene/src/packed.rs`: packed-index scalar/AVX2 decode kernels and
  their private `#[cfg(test)]` ignored benchmark. The benchmark stays in this
  module because Rust crate privacy does not let `blockscope-core` tests call a
  private scene kernel, and `#[cfg(test)]` does not alter that boundary.
- `crates/litematic/src/data.rs`: consume the existing public `states.iter()`
  contract for validation and retain first-error coordinate reporting. The
  optimized iterator implementation remains private to `blockscope-scene`; no
  benchmark-only public method or cross-crate test hook is added.
- `crates/nbt/src/decode.rs`: its private `#[cfg(test)]` ignored array-decode
  benchmark has direct access to scalar and AVX2 NBT kernels.
- `crates/litematic/src/`: a private `#[cfg(test)]` ignored benchmark times
  only the complete public production path. It does not call either private
  kernel or force a backend.
- `docs/performance.md`: baseline, results, and rejected as well as kept
  experiments.
- `tasks/todo.md`: a narrowly scoped task entry appended without disturbing
  existing work.

Production parser internals stay private; no public API is added solely for
benchmarking.

## Code Style

Follow `rustfmt`, snake_case functions, PascalCase types, and a maximum width
of 100 columns. Keep files below 800 lines by separating a substantial SIMD
kernel into a focused internal module. SIMD code needs a brief comment
explaining the bit layout or byte permutation, safety preconditions, and why
unaligned/tail accesses are valid. Every target-feature function has a safe
caller that performs runtime feature detection.

```rust
if is_x86_feature_detected!("avx2") {
    // SAFETY: AVX2 was detected above; the kernel bounds its loads and stores.
    unsafe { decode_words_avx2(bytes, &mut output) }
} else {
    decode_words_scalar(bytes, &mut output)
}
```

No `unsafe` load may read beyond the validated input slice or write beyond the
allocated output length. Untrusted lengths are checked before allocation and
SIMD dispatch, preserving all existing resource limits.

## Benchmark Scope and Backend Selection

Three separate measurements prevent an unexecuted stage or combined-kernel gain
from being misattributed:

1. **NBT array decode:** time the already-validated big-endian payload conversion
   for representative `IntArray` and `LongArray` inputs. Length validation,
   resource accounting, and output allocation stay outside this kernel timing
   and are covered by end-to-end parsing.
2. **Packed-index validation:** time scanning a constructed `PackedIndices`
   against its palette length, including the same bit widths and volumes used by
   the end-to-end input. Invalid-input timing is diagnostic only; correctness
   tests, not throughput, govern rejection behavior.
3. **End to end:** the complete production path
   `LitematicFile::parse_bytes(bytes, decode_limits, litematic_limits)` followed
   by `LitematicFile::into_scene()`, including decompression, NBT allocation,
   container validation, packed-index validation, scene statistics, and scene
   construction. This is the **final keep/revert metric**. A standalone kernel
   win alone is insufficient; each kernel is evaluated in isolation end to end
   before both retained kernels are measured together.

The end-to-end input is uncompressed, deterministic NBT containing a large
`BlockStates` long array and a nonempty `PreviewImageData` int array. This
isolates parsing rather than DEFLATE. A small compressed real-fixture smoke
measurement is supplementary and cannot replace the uncompressed comparison.

The timer starts immediately before `parse_bytes` and stops immediately after
`into_scene` returns. It excludes file read, scene hashing, mesh/material work,
rendering, and result verification. `Scene::scene_hash()` is invoked only after
the elapsed time is captured, and is compared with an expected digest outside
the timing window. The timed function uses `black_box` on the input bytes and
on the returned scene so the optimized work cannot be discarded:

```rust
let started = Instant::now();
let scene = LitematicFile::parse_bytes(
    black_box(&bytes),
    black_box(&decode_limits),
    black_box(&litematic_limits),
)?
.into_scene()?;
black_box(&scene);
let elapsed = started.elapsed();

assert_scene_statistics(&scene);
assert_eq!(scene.scene_hash().to_hex(), expected_hash);
```

The scalar/SIMD backend A/B uses completed builds that differ only in private
dispatch while both kernels remain compiled. The `blockscope-core` benchmark
itself always uses production automatic dispatch. Attribution comes from
running one-kernel-at-a-time variants and from the forced private kernel
benchmarks in `blockscope-nbt` and `blockscope-scene`; it never relies on a
cross-crate private call.

Kernel benchmarks live in `#[cfg(test)]` modules inside the crate that owns each
kernel: NBT in `blockscope-nbt`, packed indices in `blockscope-scene`. This
placement lets each benchmark call its private scalar and
`#[target_feature(enable = "avx2")]` functions directly. The complete-parser
benchmark lives in `blockscope-core` and deliberately has no backend forcing.
No environment variable, public backend enum, public parsing option, or
production global mutable switch is added.

AVX2 direct calls are guarded by `is_x86_feature_detected!("avx2")` and are
skipped with an explicit message when unavailable. The scalar benchmark always
invokes the scalar function; the SIMD benchmark always invokes the AVX2
function, rather than production automatic dispatch. Tests separately exercise
both backends and the normal auto-dispatch path. The packed-index benchmark
uses the same `.position(|value| value >= palette_len)` validation operation as
production, over a private forced-backend iterator; it does not compare
decoded entries only.

A separate scalar-baseline build temporarily disables AVX2 dispatch in the
private implementation while leaving both kernels compiled. Its end-to-end
number is compared with the restored automatic-dispatch build, alternating
completed binaries under identical conditions where practical. Direct kernel
comparisons do not substitute for this whole-parser A/B comparison. Any
measurement-only source toggle is restored immediately and is never part of the
final implementation.

## Testing Strategy

- Existing NBT and Litematica tests must pass unchanged.
- Add tests for every SIMD lane width and scalar tails, including lengths just
  below, at, and above each vector boundary.
- Compare decoded arrays byte-for-byte/value-for-value with scalar decoding;
  cover positive, negative, minimum, and maximum integer values.
- Compare packed-index scanning across all supported widths `2..=32`, words
  with crossing entries, zero-volume/tail boundaries, and values outside the
  palette. Preserve the original invalid index and `[x,y,z]` diagnostic.
- Exercise the fallback explicitly so correctness does not depend on the test
  host supporting AVX2.
- Run property/differential tests for randomized packed words where existing
  test infrastructure supports it.
- End-to-end benchmark inputs and returned scenes are passed through
  `black_box` inside the timing window. Scene statistics and `scene_hash()` are
  checked after the timer stops; neither is claimed as parser timing work.
  No test is removed or weakened to obtain a performance result.

## Boundaries

- Always: retain scalar correctness, bounds checks, resource limits, first-error
  semantics, diagnostics, canonical hashing, and output images.
- Always: measure a baseline before production optimization and re-measure the
  same workload after each independently evaluated kernel.
- Always: revert a kernel whose end-to-end gain is within run-to-run noise or
  negative; record the rejected experiment.
- Ask first: new dependencies, mandatory CPU features, changes to public file
  formats/APIs, new Sponge format support, or changes to material rendering.
- Never: require AVX2 globally, modify unrelated user edits, copy unlicensed
  reference code, skip failing assertions, or claim Sponge support.

## Success Criteria

1. A reproducible parser benchmark has a baseline before any production change.
2. Array and packed-index outputs are identical on SIMD and scalar paths,
   including malformed data and error coordinates.
3. Non-AVX2 targets continue to compile and use the fallback; the explicit
   `aarch64-unknown-linux-gnu` `cargo check` command passes. Host tests force
   both scalar and SIMD backends independently and also test auto-dispatch;
   forcing scalar at runtime is not treated as non-x86 compile verification.
   Ordinary release builds do not assume host-specific instructions.
4. Each retained SIMD path demonstrates a repeatable median improvement larger
   than measured noise in its isolated kernel benchmark **and** in the complete
   `parse_bytes + into_scene` metric, which excludes `scene_hash()`. Neutral or
   worse end-to-end experiments
   are reverted and logged in `docs/performance.md`, even if the isolated kernel
   improved.
5. Focused tests, workspace tests, formatting, and strict Clippy pass, or any
   pre-existing unrelated failure is explicitly identified with evidence.
6. Final documentation states what was accelerated, measured numbers, remaining
   bottlenecks, and that Sponge support remains outside this task.

## Implementation Outcome (2026-12-08)

The experiments are complete. Neither explicit AVX2 candidate met the complete
`parse_bytes + into_scene` keep criterion:

- NBT byte-shuffle AVX2 slowed the full parser by a mean 11.08% across six
  alternating binary pairs and was removed.
- Packed-index AVX2 changed the full parser by a mean +0.35%, inside observed
  noise, and was removed together with its new query API.

The retained change is scalar bulk NBT array conversion using
`as_chunks::<4>()` and `as_chunks::<8>()` after the existing length and resource
checks. The compiler auto-vectorizes it. Six final original/final binary pairs
improved by a mean 26.84% on the specified synthetic uncompressed workload;
batch medians ranged from 50.206-53.070 ms to 36.842-39.347 ms. This is not a
claim about all real or compressed inputs.

No explicit SIMD, unsafe SIMD load, public backend switch, or runtime AVX2
dispatch remains. The ignored benchmarks measure the final scalar paths. Forced
SIMD kernel tests and private measurement-only dispatch flags belonged to the
removed experiments and are not retained. Measurements, limits, and raw evidence
locations are recorded in `docs/performance.md` and `tasks/todo.md`.

Verification completed: focused parser tests, `cargo test --workspace`,
`cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
and the specified AArch64 `cargo check` all passed. No real `.litematic` fixture
was available in the checkout for an additional compressed-file benchmark.

