# Implementation Plan: Litematica parser SIMD

Approved spec: `tasks/parser-simd-spec.md`.

## Decisions

- Measure existing code before changing production behavior.
- NBT endian conversion belongs to `blockscope-nbt`; packed-index validation uses
  `PackedIndices::iter()` in `blockscope-scene`; full parsing belongs to
  `blockscope-core`.
- Each optimization has private forced-scalar and forced-AVX2 tests/benchmarks,
  with a safe automatic runtime dispatch. The public file and Scene APIs do not
  change.
- Each experiment is kept only when the complete `parse_bytes + into_scene`
  result improves beyond observed run-to-run noise. Hashing and verification are
  outside the timed region.
- Existing dirty files are preserved. No commit is made without explicit user
  authorization because `tasks/todo.md` contains unrelated active edits.

## Tasks

1. Add ignored private benchmarks and the task record.
   - Acceptance: current-code full parse plus Scene timing has warmup, 15 timed
     iterations, correct statistics/hash verification, and reproducible output.
   - Verify: focused benchmark commands; ordinary focused tests.
   - Files: `crates/nbt/src/decode.rs`, `crates/scene/src/packed.rs`,
     `crates/litematic/src/scene_builder.rs`, `tasks/todo.md`.
2. Attempt NBT IntArray/LongArray AVX2 conversion.
   - Acceptance: scalar/AVX2 parity at lane and tail boundaries; all old error
     and resource-limit behavior is preserved; isolated and end-to-end gains are
     measured independently.
   - Verify: NBT tests, forced kernel tests, end-to-end A/B, format and Clippy.
   - Files: `crates/nbt/src/endian.rs`, `crates/nbt/src/decode.rs`.
3. Attempt packed-index SIMD validation while keeping the public iterator API.
   - Acceptance: all widths 2..=32 and crossing words agree with scalar,
     including invalid index and first-error coordinates; full-parser gain
     exceeds noise or the entire candidate is reverted.
   - Verify: scene/core tests and independent full-parser A/B.
   - Files: `crates/scene/src/packed.rs` and a focused internal helper if needed.
4. Verify both retained candidates together and finish the record.
   - Acceptance: focused suites and workspace gate run; AArch64 compilation is
     checked; no Sponge-support claim is made; results include rejected attempts.
   - Verify: `cargo test --workspace`, `cargo fmt --all --check`, strict Clippy,
     and the target-specific `cargo check` from the spec.
   - Files: `docs/performance.md`, `tasks/todo.md`, final scoped source files.

## Risks

| Risk | Mitigation |
|---|---|
| Kernel-only improvement disappears after allocation/statistics costs | Use full parsing as the only keep/revert criterion |
| SIMD differs on crossing words or scalar tails | Differential tests across all widths and forced backends |
| Invalid instructions on non-AVX2 CPUs | Runtime detection plus scalar fallback; no global target-cpu flag |
| x86 intrinsics break other architectures | AArch64 `cargo check` and `cfg` around all x86 code |
| Unrelated dirty work is overwritten | Touch only scoped hunks and inspect diff before reporting |
