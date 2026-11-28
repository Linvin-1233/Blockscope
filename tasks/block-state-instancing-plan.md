# Plan: Block-State Instancing

Spec: `tasks/block-state-instancing-spec.md`

## Overview

Add a second resident layout to `GpuFrameSession::new_interactive`: one shared
geometry table per distinct block state plus one 16-byte record per block
instance that exposes at least one face, with per-instance AO in a side table.
At admission the session computes both candidate byte counts and uploads the
smaller layout. The compact arena from the interactive region pipeline stays
unchanged and remains the choice for full-cube scenes.

This plan touches two crates. `blockscope-mesh` gains a structured output mode
so the builder can emit per-block instance data next to (or instead of) quads.
`blockscope-render` gains the state table, the instance encoder, a second
vertex shader, and the admission choice.

## Architecture Decisions

- **The shared geometry table already exists in the mesh crate.** Every
  `BlockStateKey` resolves to a `ResolvedBlock` whose `model.quads:
  Vec<ModelQuad>` is the baked geometry for that state, and `ModelQuad` carries
  `vertices`, `normal`, `cullface`, `uv`, `texture`, `tint`, `layer`, and
  `shade`. All of those are per-state. The state table is built by encoding
  each state's `model.quads` as `CompactQuad` records relative to a unit cell,
  using the same `compact::qualify` corner rules. The spike's isolated-mesh
  approach was only for measurement and is not used in production.
- **Only ambient occlusion is per-instance.** Colour, tint, texture, layer,
  and shade come from `ModelQuad` and live in the shared table. AO depends on
  neighbours and goes in a side table indexed by instance.
- **The face mask is per model quad, not per axis.** A stair has several quads
  sharing one `cullface`, and a model can have more than six quads. The mask
  therefore has one bit per quad in the state's range, and `should_cull`
  decides each bit. States with more than 32 quads fall back to the arena
  path for their instances; no fixture has shown one, and the fallback keeps
  the record at 16 bytes.
- **The structured output is a builder mode, not a second builder.**
  `MeshBuildOptions.structured` makes `build_page` also fill a
  `Vec<BlockInstance>` on the page. The quad path is unchanged, so existing
  goldens and the arena path are untouched.
- **The instance record is 16 bytes with native wgpu attributes.**
  `position: [i16; 4]` region-local 1/16 units (`w` is zero),
  `state_and_mask: u32` (state index low 26 bits, visible-quad count or a
  packed mask handle in the high 6 bits; the mask itself is in the state
  table's per-instance side data when the state has more than 6 quads),
  `ao_index: u32` (index into the AO side table), `_pad: u32`.
  The plan fixes the exact split once the mask width is measured on the
  fixtures; the record size is the contract.
- **Admission picks the smaller layout.** Both byte counts are known after
  encoding and before upload. `000002`-shaped scenes pick the arena;
  `000001`-shaped scenes pick the state layout. The choice is per session.
- **AO side table layout.** One entry per instance, `visible_quads * 4`
  corners at 2 bits each, rounded to 4 bytes. The instance record stores the
  entry offset. The shader reads the entry with the quad index from the
  state table.

## Dependency Graph

```text
M1 builder structured mode (mesh crate)
    |
M2 state table from ResolvedBlock models + mask semantics
    |
M3 instance encoder + AO side table + admission choice (CPU only, unit tested)
    |
M4 instanced.wgsl + pipelines + draw loop + GPU parity
    |
M5 bench both layouts + record numbers
```

M1 is the only mesh-crate change. M2-M4 are render crate. M5 extends the
existing bench.

## Task List

### Task 1: Builder structured mode

**Files:** `crates/mesh/src/mesh.rs`, `crates/mesh/src/builder.rs`,
`crates/mesh/src/builder/stream.rs` (if it shares the loop), mesh tests

- Add `BlockInstance { position: [i32; 3], state: u32, visible: Vec<u8> }`
  to `MeshPage` behind `Option<...>`: the page-local block position, the
  index into the page's resolved palette, and the indices of `model.quads`
  that passed `should_cull`. Also record `ao: Vec<[u8; 4]>` per visible quad.
- Add `MeshBuildOptions.structured: bool`. When set, `build_page` pushes one
  `BlockInstance` per rendered block. The quad path is unchanged.
- The page also needs the resolved palette so the encoder can reach
  `model.quads`: store `palette: Vec<Arc<BlockModel>>` on the page when
  structured, or expose it through a new `MeshPage::model(index)` accessor.
- Tests: a page of stone, leaves, water, and a stair emits the expected
  instance count, visible-quad indices, and AO arrays; a fully enclosed
  stone block emits no instance; `structured = false` leaves every existing
  test byte-identical.

**Acceptance:** `cargo test -p blockscope-mesh` passes; existing goldens
unchanged.

### Task 2: State table

**Files:** `crates/render/src/rasterizer/gpu/state_table.rs` (new)

- `StateTable::build(models: &[Arc<BlockModel>], options) -> StateTable`:
  for each model, encode every `ModelQuad` as a `CompactQuad` relative to a
  unit cell at the origin through `compact::qualify`. Quads that do not
  qualify (float positions, billboards) mark the whole state as
  `arena_only`.
- Store `records: Vec<CompactQuad>` and `ranges: Vec<(u32 offset, u8 count)>`
  per state. Reject states with more than 32 quads as `arena_only`.
- Tests: a full cube yields 6 records with face groups 0..=5; a stair yields
  its model's quad count; a state with a float-position quad is `arena_only`;
  ranges are contiguous and cover the record vector exactly.

**Acceptance:** unit tests pass; table bytes equal `quads * 32`.

### Task 3: Instance encoder and admission choice

**Files:** `crates/render/src/rasterizer/gpu/state_table.rs`,
`crates/render/src/rasterizer/gpu/frame.rs`

- `InstanceRecord` (16 bytes, Pod) and `encode_instances(mesh, region_origin,
  state_table) -> (Vec<InstanceRecord>, Vec<u8> ao_bytes, ranges per region)`.
  Skip instances whose state is `arena_only`; those quads go to the fallback
  arena.
- Mask: `visible` indices packed into a per-instance `Vec<u8>` side table
  when the state has more than 6 quads, else inline in the record's high bits.
  Fix the split after measuring the max quad count across the fixtures.
- Admission: compute `arena_bytes` and `state_bytes = table + instances +
  ao + fallback`. Upload the smaller. Add `resident_layout()` and
  `candidate_bytes()` accessors; statistics carry `residentLayout`,
  `arenaCandidateBytes`, `stateCandidateBytes`.
- Tests: synthetic byte counts pick the arena for a full-cube scene and the
  state layout for a wall field; the reported candidate bytes match the
  spike formula on `stone_scene`.

**Acceptance:** `cargo test -p blockscope-render --features gpu --lib`
passes; no GPU test changes yet.

### Task 4: Shader, pipelines, draw loop, parity

**Files:** `crates/render/src/rasterizer/gpu/instanced.wgsl` (new),
`backend.rs`, `frame.rs`, `tests/gpu.rs`

- `instanced.wgsl`: one draw per (region, face group) over the instance
  buffer with `instance_index` expanded as `block = i / max_quads_per_state`,
  `quad = i % max_quads_per_state`; discard when `quad >= state.count` or
  the quad's face group differs from the pipeline constant or its mask bit is
  clear. Position = instance position + record corner. AO read from the side
  table at `ao_index + quad * 4 + corner`.
- Six pipelines, one per face group, with the same `FaceShades` uniform.
- Draw loop: when the state layout is resident, draw instances per region
  through the six pipelines, then the fallback arena for `arena_only` states
  and entities.
- Parity test: a partial-block scene (walls, stairs, fences) renders
  byte-identically through both layouts at the same camera. The test forces
  each layout through a `#[cfg(test)]` constructor flag so both paths run on
  the same mesh.
- Existing arena tests unchanged.

**Acceptance:** byte parity on the partial-block scene; all GPU tests pass
serial and parallel.

### Task 5: Bench and record

**Files:** `crates/cli/examples/frame_session_bench.rs`,
`docs/performance-interactive.md`

- Bench reports the chosen layout and both candidate bytes, and when both
  fit runs both so the indirection cost is visible next to the saving.
- Record `000001`, `000002`, `2w...` at 1080p. `000001` is the first scene
  that should upload on the 4 GB card; run it with `--jar 26.2-Fabric.jar`
  for the first textured interactive measurement.

**Acceptance:** numbers in `docs/performance-interactive.md` with layout
marked; `000001` resident bytes under 200 MB.

## Checkpoints

- After Task 1: mesh goldens unchanged; structured output verified.
- After Task 3: admission picks the right layout on synthetic scenes; both
  byte counts reported.
- After Task 4: byte parity on partial blocks; 000001 uploads.
- After Task 5: numbers recorded; ready for review.

## Risks and Mitigations

| Risk | Impact | Mitigation |
| --- | --- | --- |
| `ModelQuad` vertices are not on the 1/16 grid for some states | Medium | `qualify` rejects; state is `arena_only`; count them in statistics |
| A state has more than 32 quads | Low | `arena_only` fallback; measure max on fixtures in Task 3 |
| Per-instance AO makes the side table large | Medium | 2 bits per corner; 000001 worst case 9.39M x ~10 quads x 1 B ~ 90 MB, still under the arena |
| Indirection cost in VS eats the byte saving | Medium | Task 5 measures both layouts on the same scene |
| Structured mode changes quad output | High | `structured = false` default; goldens compared byte-for-byte |
| Draw count explodes: regions x face groups is unchanged, but instance draws skip empty states | Low | Same per-region structure as the arena path |

## Open Questions

- None blocking. Record size (16 B), AO placement (side table), and choice
  granularity (per session) are decided.
