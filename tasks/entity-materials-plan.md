# Implementation Plan: entity-materials

**Status:** Implemented  
**Spec:** `tasks/entity-materials-spec.md`  
**Capability map:** `tasks/entity-rendering-capability-map.md`

> Implementation note: the parts, painting, billboard, snapshot, and report
> tests live in `crates/material/tests/entity_materials.rs`; the tint and dye
> table tests live in `crates/material/src/entity/tint.rs`. Litematica excludes
> players from saved entities, so player skins are out of scope. The CLI
> `materials` report remains deferred to `entity-integration`.

## Overview

Add entity texture and tint resolution to `blockscope-material`, backed by the
existing `TextureSet` and `AssetSource`. The module produces immutable
`EntitySnapshot` objects for parallel meshing and returns texture slots, tints,
transparency, painting sizes, and fallback colors. It does not generate quads or
render.

## Architecture Decisions

- `EntityMaterialSet` uses `RefCell` for mutable loading, matching
  `MaterialSet`; `EntitySnapshot` is immutable and `Send + Sync`.
- Snapshot keys combine entity id, variant id, and resolved tint/motive/skin
  selections so equal materials are loaded once.
- `PartsVariant` gains optional `textureTints` with one entry per texture. The
  variant-level `tint` remains the default, then white.
- Tint uses the 16 wool/entity dye colors. Missing or invalid tints fall back to
  white and increment `invalid_tints`.
- Known entities with missing textures use neutral gray `9E9E9E`; unknown
  entities use magenta.
- `block`, `item`, `display`, and `special` variants return only their kind; no
  entity textures are loaded.

## Task List

### Phase 1: Catalog Delta and Core Types

- [x] Task 1: Add `textureTints` to `PartsVariant` and validate it.
- [x] Task 2: Add entity material types, diagnostics, and the tint table.

#### Checkpoint 1: Types

- [x] `cargo test -p blockscope-entity` passes with `textureTints`.
- [x] `cargo test -p blockscope-material` passes with the new types.
- [x] Dye table tests cover all 16 colors.

### Phase 2: Texture Resolution

- [x] Task 3: Resolve `parts` texture slots, tints, transparency, and fallbacks.
- [x] Task 4: Resolve painting and billboard materials.
- [x] Task 5: Build `EntitySnapshot` and the material report.

#### Checkpoint 2: Resolution

- [x] Synthetic assets cover textured, missing, and tinted paths.
- [x] Snapshot resolves all seed kinds without IO.
- [x] Snapshot is `Send + Sync` and reuses equal keys.

### Phase 3: Integration

- [x] Task 6: Export the module, document it, update changelog, run the full gate.

#### Checkpoint 3: Complete

- [x] `cargo fmt --all --check` passes.
- [x] `cargo clippy --workspace --all-targets -- -D warnings` passes.
- [x] `cargo test --workspace` passes.
- [x] `cargo xtask check` passes.
- [x] Human review before starting `text-rendering`.

## Tasks

### Task 1: Add `textureTints` to `PartsVariant`

**Description:** Extend the catalog schema with per-texture tint overrides and
validate their length and color values.

**Acceptance criteria:**
- [ ] `PartsVariant.textureTints: Vec<Option<Tint>>` deserializes from JSON.
- [ ] Length must be <= `textures.len()`; missing entries mean `None`.
- [ ] `Tint::Fixed` colors are validated with `Rgba::from_hex`.
- [ ] Existing seed data still loads.
- [ ] Schema tests cover valid, short, and too-long arrays.

**Verification:**
- [ ] `cargo test -p blockscope-entity`
- [ ] `cargo xtask entity-coverage`

**Dependencies:** none  
**Files:** `crates/entity/src/variant.rs`, `crates/entity/src/catalog.rs`,
`crates/entity/tests/schema_errors.rs`, `crates/entity/data/**/*.json`  
**Scope:** Medium

### Task 2: Add entity material types and tint table

**Description:** Add the public types, diagnostics, key, and tint resolution
helpers.

**Acceptance criteria:**
- [ ] `EntityMaterialSet`, `EntitySnapshot`, `ResolvedEntityMaterial`,
      `EntityMaterialKind`, `EntityTexture`, `EntityMaterialKey`, and
      `EntityMaterialDiagnostics` exist.
- [ ] Dye table covers all 16 numeric and named colors.
- [ ] `Fixed`, `Dye`, `Grass`, `Foliage`, and `Water` tints resolve.
- [ ] Invalid tints fall back to white and increment diagnostics.
- [ ] Types are documented and exported from the material crate.

**Verification:**
- [ ] `cargo test -p blockscope-material --test entity_tint`
- [ ] `cargo check -p blockscope-material`

**Dependencies:** none  
**Files:** `crates/material/src/entity/mod.rs`,
`crates/material/src/entity/tint.rs`, `crates/material/src/entity/types.rs`,
`crates/material/src/lib.rs`,
`crates/material/tests/entity_tint.rs`  
**Scope:** Medium

### Task 3: Resolve `parts` texture slots and fallbacks

**Description:** Load each `PartsVariant` texture into `TextureSet`, apply tint
and transparency, and record missing textures.

**Acceptance criteria:**
- [ ] Every texture slot maps to `Some(id)` or a missing fallback.
- [ ] Per-texture tint overrides variant tint; missing tint is white.
- [ ] Transparency from alpha is recorded; explicit box layers remain mesh-side.
- [ ] Known missing textures use `9E9E9E`; unknown entities use magenta.
- [ ] Diagnostics count resolved, textured, missing, invalid tints, and fallbacks.
- [ ] Repeated paths load once.

**Verification:**
- [ ] `cargo test -p blockscope-material --test entity_parts`
- [ ] Synthetic PNGs cover alpha, missing, and repeated paths

**Dependencies:** Tasks 1, 2  
**Files:** `crates/material/src/entity/catalog.rs`,
`crates/material/src/entity/tint.rs`, `crates/material/tests/entity_parts.rs`  
**Scope:** Medium

### Task 4: Resolve painting and billboard materials

**Description:** Add the non-parts texture kinds.

**Acceptance criteria:**
- [ ] Painting resolves `Motive` to a motive texture and returns width/height.
- [ ] Missing motive uses `defaultMotive` and counts a fallback.
- [ ] Billboard resolves its texture, size, layer, and tint.
- [ ] Block/item/display/special return their kind with no texture slots.

**Verification:**
- [ ] `cargo test -p blockscope-material --test entity_materials`
- [ ] Synthetic assets cover painting, billboard, and non-texture kinds

**Dependencies:** Task 3  
**Files:** `crates/material/src/entity/painting.rs`,
`crates/material/src/entity/catalog.rs`,
`crates/material/tests/entity_materials.rs`  
**Scope:** Medium

### Task 5: Build `EntitySnapshot` and the material report

**Description:** Pre-resolve a scene into an immutable snapshot and produce the
material report.

**Acceptance criteria:**
- [ ] `snapshot(scene)` loads all entity materials once per key.
- [ ] `EntitySnapshot` is `Send + Sync` and performs no IO or locking.
- [ ] `resolve` returns `None` for entities outside the snapshot.
- [ ] `report(scene)` counts kinds and diagnostics.
- [ ] Concurrency test resolves from one snapshot on multiple threads.

**Verification:**
- [ ] `cargo test -p blockscope-material --test entity_snapshot`
- [ ] `cargo test -p blockscope-material --test entity_report`

**Dependencies:** Tasks 3, 4  
**Files:** `crates/material/src/entity/snapshot.rs`,
`crates/material/src/entity/report.rs`,
`crates/material/tests/entity_snapshot.rs`  
**Scope:** Medium

### Task 6: Export, document, and run the full gate

**Description:** Wire the module into the crate, document the contract, and
verify the whole workspace.

**Acceptance criteria:**
- [ ] `EntityMaterialSet`, `EntitySnapshot`, and report types are public.
- [ ] `docs/entity-materials.md` documents paths, tint, fallbacks, and snapshot.
- [ ] `CHANGELOG.md` / `CHANGELOG.en.md` note the entity material layer.
- [ ] `tasks/todo.md` reflects completed tasks.
- [ ] No Minecraft assets or real `.litematic` files are added.

**Verification:**
- [ ] `cargo fmt --all --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo test --workspace`
- [ ] `cargo xtask check`

**Dependencies:** Tasks 1-5  
**Files:** `crates/material/src/lib.rs`, `docs/entity-materials.md`,
`CHANGELOG.md`, `CHANGELOG.en.md`, `tasks/todo.md`  
**Scope:** Small

## Risks and Mitigations

| Risk | Impact | Mitigation |
| ---- | ------ | ---------- |
| `textureTints` schema change breaks seed data | Catalog load fails | Validate length; update seed data; schema tests |
| Dye colors diverge from vanilla | Wrong sheep/wolf colors | Use the entity/wool table; test all 16 values |
| Missing textures silently disappear | Invisible entities | Neutral gray fallback + diagnostics; unknown uses magenta |
| Snapshot key collisions | Wrong texture reuse | Include resolved tint/motive/skin selections in the key |
| TextureSet identity changes after snapshot | Stale GPU atlas | Load all textures before cloning; snapshot is immutable |
| Report wiring delays integration | No CLI visibility | Keep report API ready; connect in `entity-integration` |

## Open Questions

None. The spec defaults were approved: add `textureTints`, use the wool/entity
dye table, use neutral gray for known missing textures, and defer CLI report
wiring to `entity-integration`.

## Parallelization Notes

- Tasks 1 and 2 are independent.
- Task 3 needs both.
- Task 4 needs Task 3.
- Task 5 needs Tasks 3 and 4.
- Task 6 is last.
