# Spec: Block-State Instancing

**Status:** draft for review. Follows the interactive region pipeline
(`tasks/interactive-region-pipeline-spec.md`), which stays the default path.

## Objective

Give the interactive session a second resident representation for scenes whose
exposed geometry is dominated by repeated block models, and choose between
the two at admission time by measured bytes.

The compact arena stores one 32-byte record per exposed quad. That is the
right shape when most blocks are full cubes: only the surface pays. It is the
wrong shape when the scene is many distinct non-full blocks (walls, stairs,
fences, buttons), because every instance of a state repeats the same faces.

Measured on the reference host with `state_instancing_spike`:

| Scene | Blocks | States | quads/block | Arena | Shared + per-block | Winner |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| `000001` | 9.39M | 23,814 | 8.41 | 2,411 MB | 150 MB | state, 16x |
| `2w...` | 5.25M | 50 | 2.01 | 322 MB | 80 MB | state, 4x |
| `000002` | 50.65M | 1,024 | 0.05 | 70 MB | 773 MB | arena, 11x |

99.7% of arena quads in every scene are copies of a state's isolated quads.
The per-block record is what hurts full cubes: `000002` has 49M interior
blocks that expose no face, and a per-block record charges all of them.

## Scope

### S1: State geometry table

- For each distinct block state that produces at least one opaque/cutout quad,
  build its quads once in isolation and encode them as `CompactQuad` records
  relative to a unit cell at the origin. Store one table per session: a
  `Vec<CompactQuad>` plus `[(offset, count); states]` ranges sorted by face
  group inside each state's range.
- Faces are emitted in the same corner layout as the arena path, so the
  existing compact vertex shader reconstructs them unchanged.
- Face visibility against neighbours is a per-instance mask, not baked into
  the table. The mesh builder already decides visibility per instance; this
  spec keeps that decision and only shares the geometry.

### S2: Instance record

- One record per block that exposes at least one face:
  `position: [i16; 4]` region-local 1/16 units (w = state index high bits),
  `state_and_mask: u32` (state index low 24 bits, 6-bit visible-face mask
  high), `ao: [u8; 4]` packed per-face, `light: u8`.
  Target 16 bytes. The exact layout is fixed in the plan.
- Interior blocks that expose no face get no record. This is what keeps
  full-cube scenes from paying for their interior.

### S3: Shader

- A second vertex shader, `instanced.wgsl`. Per instance it reads the state's
  quad range from the table, selects quad `instance_index % quads_per_state`,
  and applies the per-instance position offset. The 6-bit mask skips faces
  the builder already decided are hidden.
- Face-group culling still applies per draw: the draw loop emits one draw per
  (region, face group) over the instance table, and the shader discards
  quads outside the current face-group constant.
- Entity quads and non-grid geometry keep the fallback full-record path.

### S4: Admission choice

- After encoding, compute both candidate sizes:
  `arena_bytes = quads * 32` and
  `state_bytes = shared_quads * 32 + visible_quads * 16 + side + fallback`.
- **The arena wins whenever it fits the working set.** The state layout is
  chosen only when the arena does not fit. This is not a byte comparison:
  measured GPU time for the state layout is 6-9x the arena's because of
  per-vertex record decoding, and byte savings do not pay for it. See
  `docs/performance-interactive.md`.
- Report both candidate sizes in statistics (`arenaCandidateBytes`,
  `stateCandidateBytes`) and the layout actually uploaded
  (`residentLayout`).
- The budget check must validate the layout that will be uploaded. A forced
  constructor that overrides admission is refused with the byte count if its
  layout does not fit.
- If neither fits the working set, refuse with the byte count, as today.

### S5: Measurement

- Extend `frame_session_bench` to run both layouts on the same scene when
  both fit, so the GPU-time cost of the extra indirection is visible next to
  the byte saving.

## Non-goals

- Per-instance face visibility recomputed on the GPU. The builder's decision
  is reused.
- Greedy merging. Orthogonal; it reduces `quads` before either layout.
- Animated textures, entity animation, picking, UI.
- Changing offline `render`, `animate`, or `serve` defaults.

## Commands

```bash
cargo build -p blockscope-render --features gpu
cargo test -p blockscope-render --features gpu --lib
cargo test -p blockscope-render --features gpu --test gpu
cargo run --release -p blockscope-cli --example state_instancing_spike -- <file>
cargo run --release -p blockscope-cli --features gpu --example frame_session_bench -- <file>
cargo fmt --all --check
cargo clippy --workspace --all-targets --features blockscope-render/gpu,blockscope-cli/gpu -- -D warnings
```

## Project Structure

```text
crates/render/src/rasterizer/gpu/state_table.rs    shared geometry table + instance records
crates/render/src/rasterizer/gpu/instanced.wgsl    state-indexed vertex shader
crates/render/src/rasterizer/gpu/frame.rs          admission choice + draw loop
crates/render/tests/gpu.rs                         parity + choice tests
crates/cli/examples/state_instancing_spike.rs     the measurement that justified this
```

## Code Style

Same as the interactive region pipeline: `rustfmt`, `//` comments that explain
intent, files under 800 lines, English identifiers.

## Testing Strategy

- Unit tests for the instance record size and layout, the state table range
  construction, and the admission choice on synthetic byte counts.
- GPU parity: a scene of partial blocks renders byte-identically through the
  state layout and the arena layout at the same camera.
- Choice tests: `000002`-shaped (full cubes) picks arena; a synthetic wall
  field picks state; the reported candidate bytes match the spike formula.
- Existing CPU goldens, offline GPU parity, and CLI tests unchanged.

## Boundaries

- Always: keep offline defaults unchanged; a focused test after each slice;
  a commit per slice; report both candidate sizes on every interactive
  session.
- Ask first: adding a runtime dependency; changing protocol versions; making
  the state layout the default for any scene class before parity holds.
- Never: copy Sodium or Minecraft code; commit Minecraft assets or private
  `.litematic` files; silently pick the larger layout; claim 60 fps outside
  the measured envelope.

## Success Criteria

- S1-S3: a partial-block scene renders byte-identically through both layouts.
  **Met.** Parity holds on `stone_scene` at two cameras, a single block, and
  with `arena_only` fallback; 29 GPU tests.
- S4: admission uploads a layout that fits the working set, reports both
  candidate sizes, and `000001` color uploads on the reference 4 GB card.
  **Met, with the rule changed.** The arena wins whenever it fits; state is
  the fallback. `000001` color is 2,308 MB through the state layout and
  renders where the arena (2,483 MB) is refused. The earlier criterion
  "under 200 MB" came from the spike and was wrong by 15x.
- S5: `docs/performance-interactive.md` records GPU time for both layouts on
  `000001`, `000002`, and `2w...`, with the chosen layout marked. **Met.**
  Textured `000001` is also recorded: 73% of states are ineligible and the
  layout needs 11.2 GB, refused.

## Measured outcome, 2026-11-28

The layout works and is byte-exact, but it does not deliver what the spike
promised. It is 6-9x slower per frame than the compact arena on every
measured scene, its byte advantage is 1.7x rather than 16x, and with
textured models most states are ineligible so it cannot help at all. It is
kept as the fallback for scenes the arena cannot hold, which on the
reference card is color-only `000001`. The compact arena remains the
default interactive layout.

## Open Questions

1. Instance record size: 16 bytes needs a 24-bit state index and a 6-bit mask
   in one `u32`. 23,814 states fit in 15 bits; 24 leaves room for merged
   material variants. Is a 20-byte record with separate fields acceptable if
   the packed layout is awkward?
2. Per-face AO: a block has up to 6 visible faces x 4 corners. The arena
   stores AO per quad. The instance record needs AO for the whole block in
   4 bytes or less. Is per-face AO quantized to 2 bits x 24 corners (6 bytes)
   acceptable, or should AO come from a side table keyed by instance?
3. Should the choice be per session or per region? A scene can mix a full-cube
   terrain with a partial-block structure on top. Per region is finer but
   doubles the draw bookkeeping.
