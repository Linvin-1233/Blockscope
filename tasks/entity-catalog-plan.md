# Implementation Plan: entity-catalog

**Status:** Implemented  
**Spec:** `tasks/entity-catalog-spec.md`  
**Capability map:** `tasks/entity-rendering-capability-map.md`

> Implementation note: the built-in registry currently contains seed entries for
> every category and model kind, all marked `reviewed: false`. Replacing them
> with the full reviewed registry is the remaining `entity-models-*` work. The
> initial handler set is empty, so `cargo xtask entity-coverage
> --require-complete` intentionally fails until later modules register handlers.

## Overview

Create the `blockscope-entity` crate and implement the entity registry, model DSL,
variant predicates, resolver, validation, and coverage tooling. The crate is a
pure data/resolution layer: no texture loading, no quad generation, and no
rendering. Exact model data arrives later through the `entity-models-*` modules;
this plan includes seed data for every model kind so the resolver and coverage
tooling can be exercised end to end.

## Architecture Decisions

- New workspace crate `blockscope-entity` depends on `blockscope-scene`,
  `blockscope-nbt`, `blockscope-mesh` (for `RenderLayer`), `serde`, and
  `serde_json`. It must not depend on `blockscope-material`.
- JSON data is embedded with `include_str!`, parsed once through `OnceLock`, and
  validated at load time. Unknown fields are rejected.
- `EntityType` owns variant selection; `ModelFamily` owns reusable geometry.
  `VariantModel` is a tagged enum covering all seven model kinds.
- `ResolvedEntity` returns `Arc` references and resolved pose/scale/visibility
  data; attachments remain descriptors that `entity-mesh` reads through
  `NbtPath`.
- Version ranges use integer Minecraft data versions. Same-id ranges must not
  overlap; version-specific 26.x models use separate ranges/families.
- Coverage checks reviewed flags and handler ids. The initial handler set is
  empty, so `--require-complete` intentionally stays red until later modules
  register handlers.
- Unknown ids resolve to a fallback entity type (`known = false`) and a generic
  box descriptor; `entity-mesh` owns the diagnostic.

## Task List

### Phase 1: Types and Predicates

- [x] Task 1: Scaffold `blockscope-entity` and core entity types.
- [x] Task 2: Implement NBT paths and variant predicates.
- [x] Task 3: Implement model family, part, box, pose, and attachment types.

#### Checkpoint 1: Types

- [x] `cargo test -p blockscope-entity` passes.
- [x] No dependency on `blockscope-material`.
- [x] Predicate/path table tests cover missing values, coercion, and errors.

### Phase 2: Catalog and Resolution

- [x] Task 4: Add JSON loader, schema validation, and embedded data files.
- [x] Task 5: Implement version selection, variant resolution, pose, and fallback.
- [x] Task 6: Add coverage report and `cargo xtask entity-coverage`.

#### Checkpoint 2: Catalog

- [x] `EntityCatalog::builtin()` loads and validates.
- [x] Representative entities resolve to all model kinds.
- [x] Coverage lists unreviewed entries and unknown handlers.

### Phase 3: Seed Data and Integration

- [x] Task 7: Add seed registries/models for every kind and category.
- [x] Task 8: Add version data, docs, changelog, and run the full gate.

#### Checkpoint 3: Complete

- [x] `cargo fmt --all --check` passes.
- [x] `cargo clippy --workspace --all-targets -- -D warnings` passes.
- [x] `cargo test --workspace` passes.
- [x] `cargo xtask check` passes.
- [ ] Human review before starting `entity-materials`.

## Tasks

### Task 1: Scaffold `blockscope-entity` and core entity types

**Description:** Add the workspace member and the registry data types.

**Acceptance criteria:**
- [ ] `crates/entity` is a workspace member and `cargo check -p blockscope-entity` passes.
- [ ] Types exist: `EntityType`, `EntityVariant`, `VariantModel`, `EntityCategory`,
      `EntityDimensions`, `VersionRange`, `EntityCatalogError`.
- [ ] `VariantModel` is a serde-tagged enum for all seven kinds.
- [ ] `EntityCatalogErrorCode` is stable and non-panicking.

**Verification:**
- [ ] `cargo check -p blockscope-entity`
- [ ] `cargo test -p blockscope-entity`

**Dependencies:** none  
**Files:** `Cargo.toml`, `crates/entity/Cargo.toml`, `crates/entity/src/lib.rs`,
`crates/entity/src/entity_type.rs`, `crates/entity/src/error.rs`  
**Scope:** Medium

### Task 2: Implement NBT paths and variant predicates

**Description:** Add `NbtPath` parsing and `Predicate` evaluation against entity
NBT.

**Acceptance criteria:**
- [ ] Paths support `Key`, `Key.Sub`, and `Key[index]`.
- [ ] Predicates support `eq`, `in`, `exists`, `all`, `any`, `not`.
- [ ] Numeric, string, and boolean comparisons behave as specified.
- [ ] Missing paths and type mismatches are deterministic and never panic.
- [ ] Invalid predicate shapes fail schema validation.

**Verification:**
- [ ] `cargo test -p blockscope-entity --test predicate`
- [ ] Table tests for all operators and malformed paths

**Dependencies:** Task 1  
**Files:** `crates/entity/src/path.rs`, `crates/entity/src/predicate.rs`,
`crates/entity/tests/predicate.rs`  
**Scope:** Medium

### Task 3: Implement model family, part, box, pose, and attachment types

**Description:** Add the geometry DSL and static-pose/attachment descriptors.

**Acceptance criteria:**
- [ ] `ModelFamily`, `ModelPart`, `ModelBox`, `PoseRules`, `PartBinding`,
      `VisibilityBinding`, `ScaleBinding`, and `Attachment` exist.
- [ ] Validation rejects empty part trees, cycles, `from > to`, invalid texture
      indices, and negative inflate.
- [ ] Pose bindings can read 3-number NBT lists into part rotations.
- [ ] Attachments support item, block, and text kinds with NBT paths.

**Verification:**
- [ ] `cargo test -p blockscope-entity --test model`
- [ ] `cargo test -p blockscope-entity --test pose`

**Dependencies:** Tasks 1, 2  
**Files:** `crates/entity/src/model.rs`, `crates/entity/src/pose.rs`,
`crates/entity/src/attachment.rs`, `crates/entity/tests/model.rs`,
`crates/entity/tests/pose.rs`  
**Scope:** Medium

### Task 4: Add JSON loader, schema validation, and embedded data

**Description:** Parse embedded registry/model files, validate references, and
expose `EntityCatalog::builtin()`.

**Acceptance criteria:**
- [ ] `versions.json`, entity files, and model files are embedded and parsed.
- [ ] Duplicate ids/variants, missing families, overlapping version ranges,
      invalid default variants, and unknown fields fail with stable errors.
- [ ] `EntityCatalog` is `Send + Sync` and loads once.
- [ ] JSON schema version is checked.
- [ ] A synthetic invalid fixture asserts each error code.

**Verification:**
- [ ] `cargo test -p blockscope-entity --test schema`
- [ ] `cargo test -p blockscope-entity --test catalog`

**Dependencies:** Tasks 1-3  
**Files:** `crates/entity/src/catalog.rs`, `crates/entity/src/schema.rs`,
`crates/entity/data/versions.json`, `crates/entity/data/entities/*.json`,
`crates/entity/data/models/*.json`, `crates/entity/tests/schema.rs`  
**Scope:** Large; split loader and data if needed

### Task 5: Implement version selection, variant resolution, pose, and fallback

**Description:** Resolve `Entity` + data version into `ResolvedEntity`.

**Acceptance criteria:**
- [ ] Version selection chooses the highest matching range and records fallback.
- [ ] Variants match in declaration order; default fallback sets a flag.
- [ ] Pose resolution applies yaw/pitch, part bindings, visibility, and scale.
- [ ] Unknown ids return the generic fallback with `known = false`.
- [ ] All seven model kinds resolve to the expected descriptor.
- [ ] Resolution is deterministic and `Arc`-cheap.

**Verification:**
- [ ] `cargo test -p blockscope-entity --test resolve`
- [ ] Representative armor stand, horse, painting, item, display, and special
      cases

**Dependencies:** Task 4  
**Files:** `crates/entity/src/resolve.rs`, `crates/entity/tests/resolve.rs`  
**Scope:** Medium

### Task 6: Add coverage report and xtask command

**Description:** Report catalog completeness and gate releases.

**Acceptance criteria:**
- [ ] `CoverageReport` counts ids, variants, families, unreviewed entries, and
      unknown handler ids.
- [ ] `cargo xtask entity-coverage` prints a deterministic report.
- [ ] `--require-complete` exits nonzero while any entry is unreviewed or any
      handler is missing.
- [ ] Unit tests cover complete and incomplete synthetic catalogs.
- [ ] The initial handler set is empty and documented as expected.

**Verification:**
- [ ] `cargo test -p blockscope-entity --test coverage`
- [ ] `cargo xtask entity-coverage`
- [ ] `cargo xtask entity-coverage --require-complete` fails as expected

**Dependencies:** Tasks 4, 5  
**Files:** `crates/entity/src/coverage.rs`, `crates/entity/tests/coverage.rs`,
`xtask/src/tasks.rs`, `xtask/src/main.rs`, `xtask/Cargo.toml`  
**Scope:** Medium

### Task 7: Add seed registries and models for every kind

**Description:** Add small synthetic-but-valid data for every category and model
kind so resolution and coverage are exercised before full model authoring.

**Acceptance criteria:**
- [ ] At least one entity each for humanoid, animal, monster, and misc.
- [ ] All seven model kinds have a seed entry.
- [ ] Seed entries are marked `reviewed: false` and carry a source version.
- [ ] Seed textures use only repository-safe relative paths (no assets).
- [ ] Coverage counts reflect the seed data.

**Verification:**
- [ ] `cargo test -p blockscope-entity --test resolve`
- [ ] `cargo test -p blockscope-entity --test coverage`
- [ ] `cargo xtask entity-coverage`

**Dependencies:** Tasks 4-6  
**Files:** `crates/entity/data/entities/*.json`,
`crates/entity/data/models/*.json`, `crates/entity/tests/resolve.rs`  
**Scope:** Medium

### Task 8: Version data, docs, changelog, and full gate

**Description:** Populate the supported version table, document the catalog, and
run the full quality gate.

**Acceptance criteria:**
- [ ] `versions.json` lists 1.20–1.21.11 and 26.1–26.3 with sourced data versions.
- [ ] `docs/entity-catalog.md` documents the schema, resolution, coverage, and
      model authoring checklist.
- [ ] `CHANGELOG.md` / `CHANGELOG.en.md` note the catalog addition.
- [ ] `tasks/todo.md` reflects completed tasks.
- [ ] No Minecraft assets or real `.litematic` files are added.

**Verification:**
- [ ] `cargo fmt --all --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo test --workspace`
- [ ] `cargo xtask check`

**Dependencies:** Tasks 1-7  
**Files:** `crates/entity/data/versions.json`, `docs/entity-catalog.md`,
`CHANGELOG.md`, `CHANGELOG.en.md`, `tasks/todo.md`  
**Scope:** Small

## Risks and Mitigations

| Risk | Impact | Mitigation |
| ---- | ------ | ---------- |
| JSON schema grows unbounded | Hard to review and validate | Split by entity family; `deny_unknown_fields`; schema version field |
| Predicate semantics diverge across versions | Wrong variant selection | Table tests; explicit numeric/string/bool coercion rules; version-specific ranges |
| 26.x model changes | Duplicate or conflicting geometry | Separate model families and non-overlapping version ranges |
| Model data volume | Slow builds and unreadable diffs | Split files; coverage report; per-family review |
| Handler coverage not wired | Release gate falsely green | Empty initial handler set; integration test later; `--require-complete` red by default |
| New crate dependency cycle | Build failure | `blockscope-entity` never depends on `material`; entity-mesh is a separate crate |
| Exactness is subjective | Endless review | `reviewed` flag + AI checklist + maintainer sampling; structural tests are mandatory |

## Open Questions

None. The spec defaults were approved: version data generated and reviewed,
handler set supplied by `entity-mesh`, catalog records default fallback paths,
and 26.x uses separate model families.

## Parallelization Notes

- Task 1 must land first.
- Tasks 2 and 3 can proceed in parallel after Task 1.
- Task 4 needs Tasks 2 and 3.
- Tasks 5 and 6 can proceed in parallel after Task 4.
- Task 7 depends on 4-6.
- Task 8 is last.
