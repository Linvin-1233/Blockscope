# Implementation Plan: item-models

**Status:** Implemented (special geometry and trim textures pending)  
**Spec:** `tasks/item-models-spec.md`  
**Capability map:** `tasks/entity-rendering-capability-map.md`

## Overview

Create `blockscope-item`, a shared item stack/model/geometry/tint layer for held
items, item frames, item displays and block-entity items. It resolves legacy
`models/item` overrides and modern `items` definitions, generates extruded
sprite and cuboid geometry, applies display transforms, and emits `ModelQuad`
values in block units. World placement stays in `entity-mesh` and
`block-entity-details`.

## Implementation Notes

The structural item pipeline is implemented:

- Old/new item stacks, legacy overrides and modern item definitions resolve.
- Generated and cuboid geometry, display transforms, tints and special
  descriptors are covered by 30 item tests plus the full workspace gate.
- `cargo xtask item-coverage --jar <26.2 jar> --version 26.2` scans 1537
  items with 0 missing models and 0 unsupported definitions/properties/tints.
- The coverage gate is intentionally red for 62 unregistered special handlers
  and 64 trim variant textures absent from the local 26.2 Fabric jar. Both are
  deterministic gray/placeholder fallbacks today.
- Special handler geometry remains assigned to `block-entity-models` and later
  item special handlers; `item-models` returns descriptors only.
- Grass tint currently uses the fixed plains grass color, consistent with the
  existing block material policy.

The task and checkpoint lists below are the authoritative completion state.
Detailed acceptance bullets remain as the original plan record; the known gaps
above are the only unimplemented parts.

## Architecture Decisions

- New crate `blockscope-item` depends on `blockscope-material`,
  `litematic-mesh`, `litematic-scene` and `litematic-nbt`; it never depends on
  `render`, `entity-mesh`, `block-entity-models` or the CLI.
- `ItemStack` keeps both normalized `components` and the original `legacy_tag`.
  Accessors normalize old tag keys without discarding data needed by special
  handlers.
- Extend `blockscope-material` model metadata with `display`, `gui_light`,
  `builtin` and a generic item quad builder. Existing blockstate behavior and
  culling stay unchanged.
- `ItemRenderer` loads definitions, model branches and textures via
  `AssetSource`; `ItemSnapshot` is immutable, `Send + Sync`, IO-free and
  lock-free.
- `prepare` loads all branches of an item definition, so `resolve` can select a
  branch for any stack without touching assets.
- Legacy and modern loaders share `ItemModel`/`ItemPart` output. Modern
  `minecraft:item_model` wins over item id; non-minecraft namespaces fall back.
- Display transform is applied before the 26.1+ model-node transformation.
  Composite children keep their own display and node transforms.
- Generated items use front/back quads plus alpha-boundary side faces. Side
  runs are merged deterministically.
- Special models return descriptors only. Handler geometry is registered by
  later modules; `item-coverage --require-complete` stays red until then.
- World-context properties use deterministic defaults; callers can override
  them through `ItemRenderContext`.

## Task List

### Phase 1: Foundation

- [x] Task 1: Scaffold `blockscope-item`, add `ItemStack`, errors and diagnostics.
- [x] Task 2: Extend material model metadata and add the generic item quad builder.

#### Checkpoint 1: Foundation

- [x] `cargo test -p blockscope-item` passes.
- [x] `cargo test -p blockscope-material` passes with unchanged block output.
- [x] Old/new item stacks and display inheritance have tests.

### Phase 2: Legacy Geometry and Snapshot

- [x] Task 3: Implement legacy model loading, `builtin` detection and generated
      sprite geometry.
- [x] Task 4: Implement display transforms, contexts and the first
      `ItemRenderer`/`ItemSnapshot` slice.
- [x] Task 5: Implement tint sources and legacy item color rules.
- [x] Task 6: Implement cuboid/block-item geometry through the material builder.

#### Checkpoint 2: Legacy Items

- [x] Apple renders as a generated item with front/back and side quads.
- [x] Grass block renders as a cuboid item with tintindex 0.
- [x] Ground/fixed display transforms place items correctly.
- [x] Leather/potion/firework/map/grass tints have tests.

### Phase 3: Modern Definitions and Selection

- [x] Task 7: Implement modern definition loading: `model`, `composite`,
      `empty`, `bundle/selected_item`, `item_model` lookup and versioning.
- [x] Task 8: Implement modern properties and legacy overrides for bow,
      crossbow, compass, clock, elytra, brush and trim materials.
- [x] Task 9: Implement special descriptors, versioned special names and the
      handler registry.

#### Checkpoint 3: Modern Items

- [x] Modern `model`/`composite`/`select`/`range_dispatch`/`condition`/
      `special`/`empty` definitions resolve.
- [x] Bow/crossbow/compass/clock/elytra choose the expected variants.
- [x] Chest/banner/sign/head/shield/trident descriptors carry base display data.
- [x] Missing handlers are reported, not silently dropped.

### Phase 4: Snapshot, Coverage and Documentation

- [x] Task 10: Finalize snapshot preparation, diagnostics, no-IO and concurrency.
- [x] Task 11: Add `AssetSource::list` and the `ItemCoverage` report.
- [x] Task 12: Wire `cargo xtask item-coverage` and real-jar scanning.
- [x] Task 13: Export, document, real-jar checks and full gate.

#### Checkpoint 4: Complete

- [x] `cargo fmt --all --check` passes.
- [x] `cargo clippy --workspace --all-targets -- -D warnings` passes.
- [x] `cargo test --workspace` passes.
- [x] `cargo xtask check` passes.
- [x] `cargo xtask item-coverage` structurally scans a client jar.
- [x] `--require-complete` remains red until special handlers are registered.
- [ ] Human review before starting `entity-mesh`.

## Tasks

### Task 1: Scaffold `blockscope-item`, add `ItemStack`, errors and diagnostics

**Description:** Add the workspace crate and parse old/new item stacks into a
stable IR with component accessors.

**Acceptance criteria:**
- [ ] `crates/item` is a workspace member and `cargo check -p blockscope-item`
      passes.
- [ ] `ItemStack::from_nbt` accepts 1.20.4 `Count`/`tag` and 1.20.5+
      `count`/`components`.
- [ ] `item_model`, damage, custom model data, dyed color, trim material,
      block state property and component presence accessors work for both eras.
- [ ] Missing id returns `None`; invalid count falls back to 1 with a diagnostic.
- [ ] `ItemError`, `ItemDiagnostics` and `ItemMeshKind` are defined.

**Verification:**
- [ ] `cargo test -p blockscope-item stack`
- [ ] `cargo check -p blockscope-item`

**Dependencies:** none  
**Files:** `Cargo.toml`, `crates/item/Cargo.toml`, `crates/item/src/lib.rs`,
`crates/item/src/stack.rs`, `crates/item/src/error.rs`,
`crates/item/src/diagnostics.rs`  
**Scope:** Medium

### Task 2: Extend material model metadata and add the generic item quad builder

**Description:** Parse `display`, `gui_light` and `builtin` parent markers in the
shared model chain, and expose a quad builder that accepts item tint and clears
block-only behavior.

**Acceptance criteria:**
- [ ] `ModelFile` accepts `display`, `gui_light`, `overrides` and builtin parent
      paths without rejecting existing block models.
- [ ] `ModelChain` merges display per context and inherits `gui_light`.
- [ ] `builtin/generated` and `builtin/entity` are detected without requiring a
      `models/builtin/*.json` file.
- [ ] A generic builder emits quads with a caller tint callback, no blockstate
      rotation, no cullface and `shade = false`.
- [ ] Existing block model resolution and golden tests are unchanged.

**Verification:**
- [ ] `cargo test -p blockscope-material`
- [ ] `cargo test -p litematic-render golden_textures`

**Dependencies:** Task 1  
**Files:** `crates/material/src/json.rs`, `crates/material/src/model.rs`,
`crates/material/src/lib.rs`, `crates/material/tests/model.rs`  
**Scope:** Medium

### Task 3: Implement legacy model loading, builtin detection and generated geometry

**Description:** Load legacy item models, select overrides, and build
`builtin/generated` geometry for apple and multi-layer items.

**Acceptance criteria:**
- [ ] Legacy item JSON loads `parent`, `textures`, `elements`, `display`,
      `gui_light` and `overrides`.
- [ ] `builtin/generated` builds front/back, alpha side faces, layer order and
      HD scaling.
- [ ] `builtin/entity` becomes a special descriptor with base display data.
- [ ] Overrides select the last matching predicate; unknown predicates are
      diagnostic and do not match.
- [ ] Missing layer0 and missing textures produce deterministic fallbacks.

**Verification:**
- [ ] `cargo test -p blockscope-item legacy`
- [ ] `cargo test -p blockscope-item generated`
- [ ] Golden apple quad assertions

**Dependencies:** Tasks 1-2  
**Files:** `crates/item/src/definition.rs`, `crates/item/src/model.rs`,
`crates/item/src/property.rs`, `crates/item/tests/legacy.rs`  
**Scope:** Large; split generated side faces into Task 3b if needed

### Task 4: Implement display transforms, contexts and the first snapshot slice

**Description:** Apply `ItemTransform` and context selection, and add the
renderer/snapshot API that returns block-unit quads for apple.

**Acceptance criteria:**
- [ ] `ItemDisplayContext` covers none, third/first person, head, gui, ground,
      fixed and on_shelf.
- [ ] Display transforms apply center offset, translation, XYZ rotation and
      scale; left-hand mirroring matches vanilla.
- [ ] `on_shelf` falls back to `fixed`.
- [ ] `ItemRenderer::prepare` loads a legacy item; `ItemSnapshot::resolve`
      returns transformed quads for fixed and ground.
- [ ] `ItemSnapshot` is `Send + Sync` and `resolve` has no IO or locks.

**Verification:**
- [ ] `cargo test -p blockscope-item transform`
- [ ] `cargo test -p blockscope-item snapshot`
- [ ] Item frame and ground visual/golden check

**Dependencies:** Tasks 1-3  
**Files:** `crates/item/src/transform.rs`, `crates/item/src/snapshot.rs`,
`crates/item/src/model.rs`, `crates/item/tests/transform.rs`  
**Scope:** Medium

### Task 5: Implement tint sources and legacy item color rules

**Description:** Evaluate tint lists and legacy item colors, including potion,
firework, grass, map and custom model data.

**Acceptance criteria:**
- [ ] Constant, dye, grass, potion, map_color, firework, team and
      custom_model_data tint types parse and evaluate.
- [ ] Potion custom color, potion id table and default fallback work.
- [ ] Firework single/average/no-color rules match vanilla.
- [ ] Grass temperature/downfall formula matches vanilla.
- [ ] Legacy leather/potion/tipped arrow/firework star/filled map/grass rules
      apply by item id and tint index.
- [ ] Unknown tint types use white with diagnostic.

**Verification:**
- [ ] `cargo test -p blockscope-item tint`
- [ ] Golden tinted quads for leather helmet, potion and firework star

**Dependencies:** Tasks 1-3  
**Files:** `crates/item/src/tint.rs`, `crates/item/src/stack.rs`,
`crates/item/tests/tint.rs`  
**Scope:** Medium

### Task 6: Implement cuboid/block-item geometry through the material builder

**Description:** Build block item models with element rotations, UVs,
tintindex, display transforms and item render layers.

**Acceptance criteria:**
- [ ] Block/item models with `elements` emit quads with no cullface and
      `shade = false`.
- [ ] Element rotation and face UV/rotation match the material block builder.
- [ ] Tintindex maps to model definition tints; missing tint is white.
- [ ] Opaque/cutout/translucent layers follow texture transparency.
- [ ] Grass block, spyglass and a partial block item render with expected bounds.

**Verification:**
- [ ] `cargo test -p blockscope-item cuboid`
- [ ] Golden grass block and red bed composite quads

**Dependencies:** Tasks 2, 4-5  
**Files:** `crates/item/src/model.rs`, `crates/item/src/snapshot.rs`,
`crates/item/tests/cuboid.rs`  
**Scope:** Medium

### Task 7: Implement modern definition loading

**Description:** Load modern `items` definitions, resolve `item_model`, and
evaluate model/composite/empty/bundle-selected trees.

**Acceptance criteria:**
- [ ] Data version `>= 4189` loads `assets/minecraft/items/<path>.json`.
- [ ] `minecraft:item_model` wins over item id; non-minecraft namespaces fall
      back with diagnostic.
- [ ] `model`, `composite`, `empty` and `bundle/selected_item` types resolve.
- [ ] Composite child display and node transforms are preserved.
- [ ] Missing definitions and unknown types fall back deterministically.
- [ ] `transformation` is applied after display transforms; older versions
      without the field are unchanged.

**Verification:**
- [ ] `cargo test -p blockscope-item modern`
- [ ] Red bed composite and `item_model` override tests

**Dependencies:** Tasks 3-4  
**Files:** `crates/item/src/definition.rs`, `crates/item/src/model.rs`,
`crates/item/src/snapshot.rs`, `crates/item/tests/modern.rs`  
**Scope:** Large; split tree parsing and composite transforms if needed

### Task 8: Implement modern properties and legacy overrides

**Description:** Evaluate selection properties used by vanilla item models and
legacy predicates, including use/charge/trim/block-state/time/compass.

**Acceptance criteria:**
- [ ] `select`, `range_dispatch` and `condition` evaluate all properties in the
      spec table with defaults.
- [ ] `custom_model_data`, `block_state`, `has_component`, `trim_material`,
      `use_cycle`, `use_duration`, `crossbow/pull`, `charge_type`, `compass`,
      `time`, `local_time`, `context_dimension` and `bundle/has_selected_item`
      work.
- [ ] Legacy bow/crossbow/shield/fishing rod/compass/clock/elytra/trim
      overrides choose the expected variants.
- [ ] Unknown properties are diagnostic and use fallback.

**Verification:**
- [ ] `cargo test -p blockscope-item property`
- [ ] Bow/crossbow/compass/clock/elytra variant tests

**Dependencies:** Tasks 3, 7  
**Files:** `crates/item/src/property.rs`, `crates/item/src/context.rs`,
`crates/item/tests/property.rs`  
**Scope:** Large; split legacy and modern properties if needed

### Task 9: Implement special descriptors and the handler registry

**Description:** Return versioned special descriptors and track known/missing
handlers without generating special geometry.

**Acceptance criteria:**
- [ ] Modern `special` parses `base`, `model.type`, options and transformation.
- [ ] Legacy `builtin/entity` maps item ids to special kinds.
- [ ] Known kinds include banner, bed, bell, book, bundle/selected_item, chest,
      conduit, copper_golem_statue, decorated_pot, end_cube, hanging_sign, head,
      player_head, shield, shulker_box, standing_sign and trident.
- [ ] Version-specific removal/addition is reflected in coverage.
- [ ] Missing handlers keep the descriptor, emit no quads and increment
      `missing_special_handlers`.

**Verification:**
- [ ] `cargo test -p blockscope-item special`
- [ ] Chest/banner/sign descriptor tests

**Dependencies:** Tasks 7-8  
**Files:** `crates/item/src/special.rs`, `crates/item/src/definition.rs`,
`crates/item/src/snapshot.rs`, `crates/item/tests/special.rs`  
**Scope:** Medium

### Task 10: Finalize snapshot preparation, diagnostics and concurrency

**Description:** Load all branches and textures before snapshot and prove
IO-free concurrent resolution.

**Acceptance criteria:**
- [ ] `prepare` recursively loads every branch and special base model.
- [ ] `snapshot` clones models/textures/diagnostics with stable texture IDs.
- [ ] `resolve` performs no IO and takes no locks.
- [ ] Concurrent resolutions from one snapshot are deterministic.
- [ ] Diagnostics count generated, cuboid, special, missing models/textures,
      unsupported definitions/properties/tints/namespaces and missing handlers.

**Verification:**
- [ ] `cargo test -p blockscope-item snapshot`
- [ ] `cargo test -p blockscope-item concurrency`

**Dependencies:** Tasks 4-9  
**Files:** `crates/item/src/snapshot.rs`, `crates/item/src/diagnostics.rs`,
`crates/item/tests/snapshot.rs`, `crates/item/tests/concurrency.rs`  
**Scope:** Medium

### Task 11: Add `AssetSource::list` and the `ItemCoverage` report

**Description:** Enumerate item assets and structurally resolve every item into
coverage counters without wiring the CLI.

**Acceptance criteria:**
- [ ] `AssetSource::list(prefix)` works for dirs, jars and in-memory zips.
- [ ] Modern coverage scans `assets/minecraft/items/*.json`.
- [ ] Legacy coverage scans `models/item` roots and excludes referenced
      submodels.
- [ ] Report counts match `ItemCoverage`, including missing models, textures,
      unsupported data and missing handlers.
- [ ] Synthetic coverage fixtures cover both eras and all item kinds.

**Verification:**
- [ ] `cargo test -p blockscope-material source`
- [ ] `cargo test -p blockscope-item coverage`

**Dependencies:** Tasks 2, 9-10  
**Files:** `crates/material/src/source.rs`, `crates/item/src/coverage.rs`,
`crates/item/src/lib.rs`, `crates/item/tests/coverage.rs`  
**Scope:** Medium

### Task 12: Wire `cargo xtask item-coverage` and real-jar scanning

**Description:** Expose coverage through xtask with a client jar and version.

**Acceptance criteria:**
- [ ] `cargo xtask item-coverage --jar <path> --version <label>` runs.
- [ ] `--require-complete` fails on missing models, unsupported data, missing
      textures or missing handlers.
- [ ] A synthetic pack fixture exercises the command in tests.
- [ ] An ignored test scans a real client jar when configured.

**Verification:**
- [ ] `cargo test -p xtask`
- [ ] `cargo xtask item-coverage --jar <fixture> --version 26.2`

**Dependencies:** Task 11  
**Files:** `xtask/src/tasks.rs`, `xtask/src/main.rs`, `xtask/src/args.rs`,
`crates/item/tests/coverage_cli.rs`  
**Scope:** Small

### Task 13: Export, document, real-jar checks and full gate

**Description:** Wire public exports, document the contract and run the full
gate.

**Acceptance criteria:**
- [ ] Public exports include `ItemRenderer`, `ItemSnapshot`, `ItemStack`,
      `ItemRenderContext`, `ItemDisplayContext`, `ItemMesh`,
      `SpecialItemModel`, `ItemDiagnostics` and `ItemCoverage`.
- [ ] `docs/item-models.md` documents legacy/modern definitions, generated
      geometry, transforms, tints, specials, fallbacks, snapshot and coverage.
- [ ] Optional ignored tests load representative 1.20/1.21.4/26.2 jars when
      env vars are present.
- [ ] `CHANGELOG.md` / `CHANGELOG.en.md` note the item layer.
- [ ] `tasks/todo.md` reflects completed tasks.
- [ ] No Minecraft assets or real `.litematic` files are added.

**Verification:**
- [ ] `cargo fmt --all --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo test --workspace`
- [ ] `cargo xtask check`
- [ ] `cargo xtask item-coverage --jar <client.jar> --version 26.2`

**Dependencies:** Tasks 1-12  
**Files:** `crates/item/src/lib.rs`, `docs/item-models.md`, `CHANGELOG.md`,
`CHANGELOG.en.md`, `tasks/todo.md`, `crates/item/tests/real_jar.rs`  
**Scope:** Medium

## Risks and Mitigations

| Risk | Impact | Mitigation |
| ---- | ------ | ---------- |
| Display transform order differs from vanilla | Items float or clip | Calibrate against known display values and item frame/ground screenshots |
| 26.1 transformation composition order | Composite items misplace children | Golden red bed/composite tests; follow display-then-model order |
| Generated side-face complexity | Wrong silhouette or slow load | Merge alpha runs; cap side quads; synthetic HD/alpha tests |
| Modern schema drift 1.21.4ï¿?6.3 | Missing branch/property | Versioned parser, unknown fallback/diagnostics, real-jar scans |
| Legacy coverage root heuristic | Over/under-count item ids | Test with synthetic model graph; fall back to built-in id list if needed |
| Potion/firework color tables incomplete | Wrong tints | Data tables plus custom color priority; diagnostics for unknown potion ids |
| Material API change breaks block rendering | Regression in PNG/OBJ output | Keep block builder tests and golden textures green |
| Special handler registry stays empty | Item frames with chests/banners lack geometry | Coverage gate red by design; handlers registered in later modules |
| Texture ID stability | Stale GPU atlas | Load all branches before snapshot; identity test |
| Namespace handling | Custom `item_model` silently missing | Explicit namespace diagnostic and deterministic fallback |

## Open Questions

None. The spec defaults were approved: descriptors-only specials, full jar
coverage command, deterministic world context, exact generated side faces,
material model-chain extension, legacy tag normalization and special-handler
gate.

## Parallelization Notes

- Task 1 must land first.
- Task 2 must land before Tasks 3 and 6.
- Task 3 can run alongside Task 4 after Task 2; Task 4 needs generated quads.
- Task 5 can start after Task 3; Task 6 needs Tasks 2, 4 and 5.
- Task 7 needs Tasks 3-4; Task 8 needs Task 7.
- Task 9 needs Task 7 and can run alongside Task 8.
- Task 10 needs Tasks 4-9.
- Task 11 needs Tasks 9-10.
- Task 12 needs Task 11.
- Task 13 is last.
