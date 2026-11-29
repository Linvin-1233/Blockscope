# Implementation Plan: entity-data

**Status:** Implemented  
**Spec:** `tasks/entity-data-spec.md`  
**Capability map:** `tasks/entity-rendering-capability-map.md`

> Implementation note: the temporary `entity_count` mirror was not needed. The
> field was removed during the initial Scene IR migration, and Task 6 verified
> the constructor migration.

## Overview

Implement the `entity-data` module: parse litematic `Entities` into the canonical
Scene IR, normalize positions to the region min-corner coordinate system, preserve
raw NBT, update statistics/hash/heap/manifest, and cover v1 and v2+ formats with
synthetic tests. No rendering or model work happens in this slice.

## Architecture Decisions

- `Entity` lives in `blockscope-scene` and owns its raw `NbtCompound`; no typed
  variant extraction yet.
- `Region.entities: Vec<Entity>` is the source of truth. During the first two
  tasks a temporary `entity_count` mirror keeps the workspace compiling; a final
  cleanup task removes it and updates every constructor.
- `Pos` is normalized from Litematica's `Position` corner to the existing
  `Region.origin` min corner. Negative region sizes use
  `raw + (abs(size) - 1)` per axis.
- Malformed entities are skipped with `INVALID_ENTITY`; a missing id becomes
  `minecraft:unknown` with `MISSING_ENTITY_ID`. No single entity can fail the
  whole file.
- The scene hash keeps `blockscope-scene-v1`; entity-free hashes stay byte-identical.
  Entity-bearing hashes now cover id, position, rotation, motion, and NBT.
- The manifest schema is unchanged; only counts become truthful. Entity detail
  output is deferred to `entity-integration`.

## Task List

### Phase 1: Scene IR

- [x] Task 1: Add `Entity` IR and `Region.entities` (temporary count mirror).
- [x] Task 2: Move statistics, heap, hash, manifest, and diagnostics to entities.

#### Checkpoint 1: Scene IR

- [x] `cargo test -p blockscope-scene` passes.
- [x] Entity-free scene hashes are unchanged.
- [x] `Scene::heap_bytes` counts entity NBT.

### Phase 2: Parser

- [x] Task 3: Parse v2+ `Entities` and normalize positions.
- [x] Task 4: Parse v1 `Pos` + `EntityData` wrappers.
- [x] Task 5: Cover malformed entities, defaults, duplicates, and negative sizes.

#### Checkpoint 2: Parser

- [x] `cargo test -p blockscope-core` passes.
- [x] v1 and v2+ synthetic fixtures produce the expected IR.
- [x] Negative-size region positions match block coordinates.
- [x] Every dropped entity has a diagnostic.

### Phase 3: Cleanup and Integration

- [x] Task 6: Remove `entity_count` and migrate all constructors.
- [x] Task 7: Add CLI golden fixture and verify `inspect` / `stats`.
- [x] Task 8: Update format docs and run the full gate.

#### Checkpoint 3: Complete

- [x] `cargo fmt --all --check` passes.
- [x] `cargo clippy --workspace --all-targets -- -D warnings` passes.
- [x] `cargo test --workspace` passes.
- [x] `cargo xtask check` passes (`just` is not on PATH in this environment).
- [ ] Human review before starting `entity-catalog`.

## Tasks

### Task 1: Add `Entity` IR and `Region.entities`

**Description:** Add the canonical entity type and the region field. Keep the
existing `entity_count` field temporarily so other crates keep compiling; the
new field is the future source of truth.

**Acceptance criteria:**
- [ ] `Entity` has `id`, `local_pos: [f64;3]`, `rotation: [f32;2]`,
      `motion: Option<[f64;3]>`, and `data: NbtCompound`.
- [ ] `Region` exposes `entities: Vec<Entity>` and still exposes the temporary
      `entity_count` for compatibility.
- [ ] `blockscope-scene` re-exports `Entity`.

**Verification:**
- [ ] `cargo test -p blockscope-scene`
- [ ] `cargo check --workspace`

**Dependencies:** none  
**Files:** `crates/scene/src/entity.rs`, `crates/scene/src/region.rs`,
`crates/scene/src/lib.rs`  
**Scope:** Small

### Task 2: Move scene consumers to entities

**Description:** Use `entities` for statistics, heap accounting, scene hash,
manifest counts, and diagnostics. Remove `EntitiesIgnored` from the diagnostic
enum. Keep the temporary `entity_count` in sync where constructors still set it.

**Acceptance criteria:**
- [ ] `BlockStatistics.entities` sums `region.entities.len()`.
- [ ] `Scene::heap_bytes` includes the entity vector, id strings, and NBT.
- [ ] `scene_hash` hashes entity count, id, position bits, rotation bits,
      motion presence and bits, and NBT; entity-free hashes are unchanged.
- [ ] Manifest region/statistics counts derive from entities.
- [ ] `ENTITIES_IGNORED` is removed; no entity-bearing file emits it.

**Verification:**
- [ ] `cargo test -p blockscope-scene`
- [ ] Golden manifest check for an entity-free fixture
- [ ] `cargo check --workspace`

**Dependencies:** Task 1  
**Files:** `crates/scene/src/statistics.rs`, `crates/scene/src/scene.rs`,
`crates/scene/src/hash.rs`, `crates/scene/src/manifest.rs`,
`crates/scene/src/diagnostic.rs`  
**Scope:** Medium

### Task 3: Parse v2+ Entities and normalize positions

**Description:** Parse the direct compound format, extract fields, normalize
negative-size regions, and copy the entity list through `RegionData` into
`Region`.

**Acceptance criteria:**
- [ ] `id`, `Pos`, `Rotation`, `Motion`, and raw NBT are preserved.
- [ ] `Pos` is normalized to the region min corner using the size sign.
- [ ] Missing id becomes `minecraft:unknown` + `MISSING_ENTITY_ID`.
- [ ] Missing/invalid/non-finite/over-limit `Pos` skips the entity +
      `INVALID_ENTITY`.
- [ ] Missing/invalid `Rotation` defaults to `[0,0]`; invalid `Motion` becomes
      `None`; both keep the entity.
- [ ] Duplicate positions and list order are preserved.
- [ ] `RegionData` and `scene_builder` pass entities through.

**Verification:**
- [ ] `cargo test -p blockscope-core`
- [ ] New v7 synthetic fixture asserts id, position, rotation, motion, NBT
- [ ] Negative-size fixture asserts a fractional position conversion

**Dependencies:** Task 1  
**Files:** `crates/litematic/src/data.rs`,
`crates/litematic/src/scene_builder.rs`,
`crates/litematic/tests/support/mod.rs`,
`crates/litematic/tests/region_data.rs`  
**Scope:** Medium

### Task 4: Parse v1 entity wrappers

**Description:** Support the v1 `Pos` + `EntityData` wrapper, including fallback
to wrapper `id` and `EntityData.Pos` when needed.

**Acceptance criteria:**
- [ ] Wrapper `Pos` is authoritative when both positions exist.
- [ ] Wrapper `id` is used when `EntityData.id` is missing.
- [ ] Missing `EntityData` or position skips the entity with `INVALID_ENTITY`.
- [ ] Raw `EntityData` is preserved as `Entity.data`.

**Verification:**
- [ ] `cargo test -p blockscope-core`
- [ ] v1 synthetic fixture asserts the parsed entity and diagnostics

**Dependencies:** Task 3  
**Files:** `crates/litematic/src/data.rs`,
`crates/litematic/tests/region_data.rs`  
**Scope:** Small

### Task 5: Edge-case and diagnostic coverage

**Description:** Add focused tests for malformed and boundary inputs so parser
behavior is locked down before other crates consume the IR.

**Acceptance criteria:**
- [ ] Tests cover missing id, missing `Pos`, wrong-length `Pos`, NaN/Inf,
      coordinate overflow, invalid rotation, invalid motion, and invalid payload.
- [ ] Tests cover multiple entities at one position and deterministic order.
- [ ] Tests cover entities outside block bounds but inside coordinate limits.
- [ ] Tests cover negative region sizes with positive and negative fractional
      positions.
- [ ] No malformed entity causes a panic or a hard parse failure.

**Verification:**
- [ ] `cargo test -p blockscope-core`
- [ ] `cargo test -p blockscope-scene`

**Dependencies:** Tasks 3, 4  
**Files:** `crates/litematic/tests/region_data.rs`,
`crates/litematic/tests/support/mod.rs`  
**Scope:** Medium

### Task 6: Remove `entity_count` and migrate constructors

**Description:** Remove the temporary mirror and update every `Region` literal
in tests, examples, and support modules to use `entities: Vec::new()`. This is a
mechanical, compiler-driven change.

**Acceptance criteria:**
- [ ] `Region` has no `entity_count` field.
- [ ] All crates compile with `entities`.
- [ ] Statistics, manifest, and hash continue to pass.
- [ ] No silent compatibility shim remains.

**Verification:**
- [ ] `cargo check --workspace`
- [ ] `cargo test --workspace`

**Dependencies:** Tasks 2, 3, 4, 5  
**Files:** `crates/scene/src/region.rs`, `crates/scene/src/manifest.rs`,
`crates/scene/src/hash.rs`, `crates/scene/src/statistics.rs`,
`crates/litematic/src/scene_builder.rs`, plus test/example constructors in
`crates/scene`, `crates/mesh`, `crates/material`, `crates/render`, `crates/cli`,
`crates/litematic`  
**Scope:** Large but mechanical; split into two commits if needed (production
first, test support second)

### Task 7: CLI golden fixture and output check

**Description:** Add a synthetic entity-bearing fixture to the golden manifest
corpus and verify `inspect` / `stats` report the parsed count. Entity-free
golden manifests must remain unchanged.

**Acceptance criteria:**
- [ ] A golden fixture contains at least two entities and an invalid entity.
- [ ] `inspect --json` reports the correct region and statistics counts.
- [ ] `stats` reports the correct entity count.
- [ ] `validate` succeeds with warnings for the invalid entity.
- [ ] Entity-free golden manifests are byte-identical.

**Verification:**
- [ ] `$env:UPDATE_GOLDEN = "1"; cargo test -p blockscope-cli --test golden`
- [ ] Review the golden diff
- [ ] `cargo test -p blockscope-cli`

**Dependencies:** Tasks 3, 4, 5, 6  
**Files:** `crates/cli/tests/support/mod.rs`, `crates/cli/tests/golden.rs`,
`fixtures/golden/`  
**Scope:** Medium

### Task 8: Documentation and full gate

**Description:** Update the litematic format notes and task tracker, then run the
full quality gate.

**Acceptance criteria:**
- [ ] `docs/litematic-format.md` documents v1/v2+ entity formats, coordinate
      normalization, diagnostics, and the removal of `ENTITIES_IGNORED`.
- [ ] `tasks/todo.md` reflects completed tasks.
- [ ] `CHANGELOG.md` / `CHANGELOG.en.md` note the parser change if this lands in
      a release slice.
- [ ] No Minecraft assets or real `.litematic` files are added.

**Verification:**
- [ ] `cargo fmt --all --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo test --workspace`
- [ ] `just check`

**Dependencies:** Tasks 1-7  
**Files:** `docs/litematic-format.md`, `tasks/todo.md`, `CHANGELOG.md`,
`CHANGELOG.en.md`  
**Scope:** Small

## Risks and Mitigations

| Risk | Impact | Mitigation |
| ---- | ------ | ---------- |
| Negative-size coordinate conversion is wrong | Entities offset in every later stage | Table tests with positive/negative fractional positions and an explicit formula in the spec |
| Removing `entity_count` touches many constructors | Noisy diff, temporary broken tree | Keep a temporary mirror through Phase 1-2, then remove it in one mechanical task |
| Entity-bearing scene hashes change | Golden/cache churn | Keep entity-free hashes byte-identical; update only the new entity golden |
| v1 wrapper variants differ from the reference | Misparse older files | Follow Litematica `readEntitiesFromNBT_v1`; add wrapper and fallback tests |
| Entity NBT inflates memory | OOM on container-heavy schematics | Count NBT in `heap_bytes`; defer a skip switch to `entity-integration` |
| Removing `ENTITIES_IGNORED` breaks consumers | Diagnostic contract change | Document it; keep the diagnostic vocabulary stable for future skip flags |

## Open Questions

None. The spec defaults were approved: counts-only manifest, hash stays
`blockscope-scene-v1`, out-of-region entities are kept, `ENTITIES_IGNORED` is
removed, and v1 wrapper `Pos` wins.

## Parallelization Notes

- Task 1 must land first.
- Tasks 3 and 4 are sequential (v1 wrapper builds on the v2+ helpers).
- Task 5 can run alongside Task 7 fixture preparation once Tasks 3-4 land.
- Task 8 is sequential and runs last.
