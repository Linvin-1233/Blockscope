# Implementation Plan: entity-mesh

**Status:** Implemented (exact model data and special handlers pending)  
**Spec:** `tasks/entity-mesh-spec.md`  
**Capability map:** `tasks/entity-rendering-capability-map.md`

## Implementation Notes

The entity mesh pipeline is implemented and wired into the CLI:

- `TextureSet::append`/`fork`, `Quad.billboard`, and
  `RenderOptions.render_bounds` are in place.
- Parts geometry, pose, root transform, block/item/painting/billboard/display/
  text/special kinds, and item/block/text attachments are covered by 31
  `blockscope-entity-mesh` tests plus the full workspace gate.
- `render`, `mesh`, `animate`, `bench`, and `serve` use the shared
  `PreparedScene` textures and render bounds. Scenes with entities fall back to
  full-mesh rendering; streaming `serve` rejects entity scenes explicitly.
- The special handler registry is empty; unknown specials render a magenta
  placeholder and keep the release gate red.
- `entity-models-*` still needs reviewed exact model data; the current seed
  families only prove the pipeline.


## Overview

Create `blockscope-entity-mesh`, the geometry and placement layer that turns
`ResolvedEntity` plus material/item/text snapshots into renderable
`MeshPage`/`Quad` values. It covers all seven model kinds, static pose,
attachments, block/item/text displays, billboards, texture merging, entity
bounds, and CLI integration with the existing block mesh. Exact per-entity model
data stays in `entity-models-*`; this module provides the engine and fallbacks.

## Architecture Decisions

- New crate `blockscope-entity-mesh` depends on `blockscope-entity`,
  `blockscope-material`, `blockscope-item`, `blockscope-text`,
  `blockscope-mesh`, `blockscope-scene`, and `blockscope-nbt`. It never depends
  on the CLI, worker, or renderer.
- Entity pages are appended as independent `MeshPage` values, even when they
  share an origin with a block page. This avoids remapping block float tables
  and keeps the block mesh byte-identical.
- `TextureSet::append` merges material, entity, item, and text textures once
  during mesh build. Every quad in the combined mesh references that single
  set; renderer paths stop assuming `MaterialSnapshot.textures()`.
- Billboards are resolved at projection time through `Quad.billboard` and the
  camera basis. The GPU backend falls back to CPU when any billboard quad is
  present; no silently wrong orientation.
- Camera framing uses `RenderOptions.render_bounds`, computed as the union of
  block bounds and entity geometry. `Scene.bounds` and block statistics remain
  unchanged.
- `Attachment` keeps `ItemDisplayContext::Fixed`; model-data `TransformSpec`
  positions the item. If a later model cannot be expressed, add
  `Attachment.display_context` in a dedicated catalog change.
- Special handlers return entity-space `ModelQuad`s. Unknown handlers produce a
  magenta placeholder box and diagnostics; the release gate stays red until
  handlers are registered.
- Text display uses the existing `TextSnapshot` layout at 0.025 blocks per font
  pixel with vanilla's horizontal centering and bottom origin.
- Initial model data remains seed/placeholder. `entity-mesh` proves the
  pipeline end-to-end; `entity-models-*` supplies reviewed exact data.

## Task List

### Phase 1: Shared API Foundation

- [ ] Task 1: Add `TextureSet::append` and missing-path merge tests.
- [ ] Task 2: Add `Quad.billboard`, CPU projection, and GPU fallback.
- [ ] Task 3: Add `RenderOptions.render_bounds` and effective-bounds camera/policy.

#### Checkpoint 1: Shared APIs

- [ ] `cargo test -p blockscope-material` passes.
- [ ] `cargo test -p blockscope-mesh` passes with unchanged block output.
- [ ] `cargo test -p blockscope-render` passes, including billboard and bounds.
- [ ] `cargo xtask check` passes.

### Phase 2: Entity Mesh Core

- [ ] Task 4: Scaffold `blockscope-entity-mesh`, errors, diagnostics, transforms,
      texture merge, and page builder.
- [ ] Task 5: Implement box UV geometry, mirror, inflate, and render layers.
- [ ] Task 6: Implement part hierarchy, pose, root transform, entity iteration,
      statistics, and bounds.

#### Checkpoint 2: Core Geometry

- [ ] A synthetic `parts` entity becomes pages with expected quads/UVs.
- [ ] Yaw/pitch/scale/pose/visibility move vertices correctly.
- [ ] Texture offsets for material, entity, item, and text are stable.
- [ ] Entity mesh is `Send + Sync`, IO-free, and deterministic.

### Phase 3: Model Kinds

- [ ] Task 7: Implement `block` kind and block-state collection.
- [ ] Task 8: Implement `item` kind, item-stack collection, and item frames.
- [ ] Task 9: Implement `painting` and `billboard` kinds.
- [ ] Task 10: Implement display transformations and item/block displays.
- [ ] Task 11: Implement `text_display` with real text layout.
- [ ] Task 12: Implement item/block/text attachments.
- [ ] Task 13: Implement special handler registry and placeholder fallback.

#### Checkpoint 3: All Kinds

- [ ] Every `VariantModel` variant produces deterministic quads or a documented
      descriptor/diagnostic.
- [ ] Block display, item display, text display, painting, billboard, and
      attachments have golden tests.
- [ ] Missing model/texture/item/text/special data remains visible and diagnosed.
- [ ] `cargo test -p blockscope-entity-mesh` passes.

### Phase 4: Integration and Release Gate

- [ ] Task 14: Merge entity pages into the block mesh and wire non-streaming
      `render`/`mesh`.
- [ ] Task 15: Wire streaming, combined textures, render bounds, and shared
      `PreparedScene` consumers.
- [ ] Task 16: Export, document, goldens, real-jar checks, changelog, full gate.

#### Checkpoint 4: Complete

- [ ] PNG, OBJ, and PLY output include entities.
- [ ] Camera framing covers entities outside block bounds.
- [ ] Streaming and non-streaming outputs match.
- [ ] `cargo fmt --all --check` passes.
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` passes.
- [ ] `cargo test --workspace` passes.
- [ ] `cargo xtask check` passes.
- [ ] `cargo xtask entity-coverage` remains red only for reviewed model data
      and missing handlers, not for missing mesh infrastructure.
- [ ] Human review before `entity-models-*`.

## Tasks

### Task 1: Add `TextureSet::append` and missing-path merge tests

**Description:** Append one texture set to another and return the ID offset so
material, entity, item, and text quads can share one renderer texture set.

**Acceptance criteria:**
- [ ] `TextureSet::append(&other) -> u16` copies texture `Arc`s, transparency,
      bytes, missing counts, and missing paths.
- [ ] Existing lookup entries keep their original IDs; new paths map to
      `offset + source_id`.
- [ ] The merged set's identity token changes so GPU caches invalidate.
- [ ] ID overflow and byte-budget behavior are diagnosed or rejected without
      partial state.
- [ ] Duplicate missing paths are deterministic and deduplicated.

**Verification:**
- [ ] `cargo test -p blockscope-material texture`
- [ ] `cargo test -p blockscope-material`

**Dependencies:** none  
**Files:** `crates/material/src/texture.rs`, `crates/material/src/lib.rs`  
**Scope:** Small

### Task 2: Add `Quad.billboard`, CPU projection, and GPU fallback

**Description:** Carry billboard mode on quads and orient them from the camera
basis during CPU projection. Force CPU when billboard quads exist.

**Acceptance criteria:**
- [ ] `BillboardMode` and `Quad.billboard` default to `None`; block meshes are
      byte-identical.
- [ ] `Mesh::has_billboards()` scans pages without changing page ordering.
- [ ] CPU projection supports `Center`, `Vertical`, and `Horizontal` with
      documented degenerate fallbacks.
- [ ] GPU dispatch falls back to CPU when `has_billboards()` is true.
- [ ] Billboard UVs, tint, layer, and normal remain stable.

**Verification:**
- [ ] `cargo test -p blockscope-mesh`
- [ ] `cargo test -p blockscope-render billboard`
- [ ] `cargo test -p blockscope-render`

**Dependencies:** none  
**Files:** `crates/mesh/src/mesh.rs`, `crates/mesh/src/lib.rs`,
`crates/render/src/rasterizer/project.rs`,
`crates/render/src/rasterizer.rs`, `crates/render/src/rasterizer/gpu/frame.rs`  
**Scope:** Medium

### Task 3: Add `RenderOptions.render_bounds` and effective-bounds camera/policy

**Description:** Allow callers to frame the camera on block plus entity bounds
without mutating `Scene.bounds`.

**Acceptance criteria:**
- [ ] `RenderOptions.render_bounds: Option<Bounds>` defaults to `None`.
- [ ] `Camera::new`, backend precision policy, and GPU-safe checks use the
      effective bounds.
- [ ] Existing renders with `None` are byte-identical.
- [ ] Public helpers document the override and keep `Scene.bounds` unchanged.

**Verification:**
- [ ] `cargo test -p blockscope-render camera`
- [ ] `cargo test -p blockscope-render`
- [ ] `cargo test -p blockscope-cli`

**Dependencies:** none  
**Files:** `crates/render/src/options.rs`, `crates/render/src/camera.rs`,
`crates/render/src/rasterizer.rs`, `crates/render/src/rasterizer/policy.rs`  
**Scope:** Small

### Task 4: Scaffold `blockscope-entity-mesh`, errors, diagnostics, transforms,
texture merge, and page builder

**Description:** Add the workspace crate and the reusable pieces every kind
needs: matrix/quaternion math, error/diagnostic types, texture offsets, page
grouping, and statistics.

**Acceptance criteria:**
- [ ] `crates/entity-mesh` is a workspace member and `cargo check` passes.
- [ ] `Transform` supports translate/scale/rotate XYZ/quaternion and point and
      vector application.
- [ ] `EntityMeshError`, `EntityMeshDiagnostic`, and `EntityMeshStatistics` are
      defined with stable codes.
- [ ] Texture offsets are applied once for material/entity/item/text.
- [ ] Page builder groups quads by origin and rejects i32 overflow.

**Verification:**
- [ ] `cargo test -p blockscope-entity-mesh transform`
- [ ] `cargo test -p blockscope-entity-mesh texture`
- [ ] `cargo check -p blockscope-entity-mesh`

**Dependencies:** Task 1  
**Files:** `Cargo.toml`, `crates/entity-mesh/Cargo.toml`,
`crates/entity-mesh/src/lib.rs`, `error.rs`, `diagnostics.rs`,
`transform.rs`, `texture.rs`, `mesh.rs`  
**Scope:** Medium

### Task 5: Implement box UV geometry, mirror, inflate, and render layers

**Description:** Emit the six faces of a model box with vanilla box-unwrap UVs
and the correct layer, tint, normal, and texture slot.

**Acceptance criteria:**
- [ ] Non-cubic boxes map all six faces to the correct UV rectangles.
- [ ] Mirror flips U within each face; inflate expands all six sides.
- [ ] Per-box layer overrides texture alpha classification.
- [ ] Missing textures use the resolved fallback color.
- [ ] Generated quads have no cullface, AO 3, and `shade = true`.

**Verification:**
- [ ] `cargo test -p blockscope-entity-mesh geometry`
- [ ] Golden UV assertions with a synthetic 64x64 texture
- [ ] `cargo test -p blockscope-entity-mesh`

**Dependencies:** Tasks 4  
**Files:** `crates/entity-mesh/src/geometry.rs`,
`crates/entity-mesh/src/tint.rs`, `crates/entity-mesh/tests/geometry.rs`  
**Scope:** Medium

### Task 6: Implement part hierarchy, pose, root transform, entity iteration,
statistics, and bounds

**Description:** Build a complete `parts` entity mesh from the catalog,
including region origin, yaw/pitch, pose bindings, hidden parts, scale, and
page/bounds/stat aggregation.

**Acceptance criteria:**
- [ ] Parent/child pivots and rotations compose in Z-Y-X order.
- [ ] Pose bindings replace static rotations; hidden parts hide descendants.
- [ ] Root transform uses `translate(region.origin + local_pos)`,
      `translate(family.translation)`, `scale(pose.scale)`,
      `rotate_y(180 - yaw)`.
- [ ] Head pitch is applied as `-pitch` on the head part.
- [ ] Unknown entities use the fallback family and magenta; missing models use
      neutral gray.
- [ ] `EntityMesh` is `Send + Sync` and deterministic across concurrent builds.

**Verification:**
- [ ] `cargo test -p blockscope-entity-mesh parts`
- [ ] `cargo test -p blockscope-entity-mesh snapshot`
- [ ] `cargo test -p blockscope-entity-mesh concurrency`

**Dependencies:** Tasks 4-5  
**Files:** `crates/entity-mesh/src/parts.rs`,
`crates/entity-mesh/src/snapshot.rs`,
`crates/entity-mesh/tests/parts.rs`, `tests/snapshot.rs`  
**Scope:** Large; split pose from root transform if needed

### Task 7: Implement `block` kind and block-state collection

**Description:** Render falling blocks and block displays through
`MaterialSnapshot` and collect entity-referenced block states before snapshot.

**Acceptance criteria:**
- [ ] Legacy `Name`/`Properties` and `BlockState` strings parse to
      `BlockStateKey`.
- [ ] Falling block applies `(-0.5, 0, -0.5)`; block display does not.
- [ ] Display transformation is applied before the entity root.
- [ ] Block quads clear cullface and use AO 3 while preserving shade/tint/layer.
- [ ] `collect_block_states(scene)` returns deterministic unique states for CLI
      material preloading.
- [ ] Missing states render magenta with a diagnostic.

**Verification:**
- [ ] `cargo test -p blockscope-entity-mesh block`
- [ ] Synthetic falling-block and block-display golden tests

**Dependencies:** Tasks 4-6  
**Files:** `crates/entity-mesh/src/block.rs`,
`crates/entity-mesh/src/snapshot.rs`, `crates/entity-mesh/tests/block.rs`  
**Scope:** Medium

### Task 8: Implement `item` kind, item-stack collection, and item frames

**Description:** Render dropped items, item frames, and item displays through
`ItemSnapshot`, and collect entity item stacks before snapshot.

**Acceptance criteria:**
- [ ] Dropped items use `ItemDisplayContext::Ground`.
- [ ] Item frames use `Fixed`, apply `ItemRotation * 45°`, and include a
      placeholder frame body.
- [ ] `item_display` uses its NBT context and 180° Y pre-rotation.
- [ ] Special item meshes keep the descriptor and increment
      `missing_special_handlers` without emitting wrong geometry.
- [ ] `collect_item_stacks(scene)` covers `Item`, `HandItems`, `ArmorItems`,
      `Item` paths in displays, and attachment sources.

**Verification:**
- [ ] `cargo test -p blockscope-entity-mesh item`
- [ ] Synthetic item entity/frame/display golden tests

**Dependencies:** Tasks 4-6  
**Files:** `crates/entity-mesh/src/item.rs`,
`crates/entity-mesh/src/snapshot.rs`, `crates/entity-mesh/tests/item.rs`  
**Scope:** Medium

### Task 9: Implement `painting` and `billboard` kinds

**Description:** Build painting canvases/backs from motive size and camera-facing
billboard quads from entity textures.

**Acceptance criteria:**
- [ ] Painting facing 0–3 positions the canvas and back at `±1/32`.
- [ ] Motive width/height scale the canvas; back texture falls back to color.
- [ ] Billboard quads use `Center`, size, tint, and layer from the variant.
- [ ] Missing painting motive or texture falls back deterministically.
- [ ] Golden tests cover all four facings and one billboard.

**Verification:**
- [ ] `cargo test -p blockscope-entity-mesh painting`
- [ ] `cargo test -p blockscope-entity-mesh billboard`

**Dependencies:** Tasks 4-6  
**Files:** `crates/entity-mesh/src/painting.rs`,
`crates/entity-mesh/src/billboard.rs`, `crates/entity-mesh/tests/painting.rs`,
`tests/billboard.rs`  
**Scope:** Medium

### Task 10: Implement display transformations and item/block displays

**Description:** Parse the NBT `transformation` compound and orientation modes,
then apply them to item and block display contents.

**Acceptance criteria:**
- [ ] `translation`, `left_rotation`, `right_rotation`, `scale` compose as
      `T * L * R * S`.
- [ ] Zero-length quaternions and non-finite values fall back to identity with
      a diagnostic.
- [ ] `fixed` uses `rotate_y(-yaw) * rotate_x(pitch)`.
- [ ] Non-fixed billboard modes set `Quad.billboard` correctly.
- [ ] Unknown billboard strings use `fixed` and diagnose.
- [ ] Item/block display golden tests cover rotation and scale.

**Verification:**
- [ ] `cargo test -p blockscope-entity-mesh display`
- [ ] `cargo test -p blockscope-entity-mesh billboard`

**Dependencies:** Tasks 6-9  
**Files:** `crates/entity-mesh/src/display.rs`,
`crates/entity-mesh/src/transform.rs`, `crates/entity-mesh/tests/display.rs`  
**Scope:** Medium

### Task 11: Implement `text_display` with real text layout

**Description:** Convert `TextSnapshot` layout pixels into entity-space quads
with background, opacity, alignment, and billboard support.

**Acceptance criteria:**
- [ ] `text`, `line_width`, `alignment`, `text_opacity`, `background`,
      `default_background`, `see_through`, and `shadow` are parsed.
- [ ] Text maps to `x = (px + 1 - width/2) * 0.025`,
      `y = ((height - 1) - py) * 0.025`.
- [ ] Background sits at `z = -0.00025`; glyphs at `z = 0`.
- [ ] Missing text snapshot or font skips text with a diagnostic.
- [ ] Multi-line and center/right alignment golden tests pass.

**Verification:**
- [ ] `cargo test -p blockscope-entity-mesh text`
- [ ] Synthetic text-display golden test

**Dependencies:** Tasks 6, 10  
**Files:** `crates/entity-mesh/src/text.rs`,
`crates/entity-mesh/tests/text.rs`  
**Scope:** Medium

### Task 12: Implement item/block/text attachments

**Description:** Attach subsystem quads to model parts with `TransformSpec`
and `when` predicates.

**Acceptance criteria:**
- [ ] Attachment transform composes after the part transform.
- [ ] Item attachments use `Fixed` and `ItemSnapshot`; block attachments center
      at `(-0.5, 0, -0.5)`; text uses 0.025 scale.
- [ ] `when` predicates gate all attachment kinds.
- [ ] Missing item/text snapshots skip that attachment with a diagnostic.
- [ ] Attachment quads use the correct texture offset and shade flag.

**Verification:**
- [ ] `cargo test -p blockscope-entity-mesh attachment`
- [ ] Armor-stand synthetic attachment golden test

**Dependencies:** Tasks 6-8, 11  
**Files:** `crates/entity-mesh/src/attachment.rs`,
`crates/entity-mesh/tests/attachment.rs`  
**Scope:** Medium

### Task 13: Implement special handler registry and placeholder fallback

**Description:** Resolve `VariantModel::Special` through a registry and keep
unknown handlers visible.

**Acceptance criteria:**
- [ ] `SpecialEntityRegistry` registers handlers by name and is `Send + Sync`.
- [ ] Registered handlers receive entity, resolved model, material, and data
      version; returned quads get root transform and texture offset.
- [ ] Unknown handlers emit a magenta box based on entity dimensions.
- [ ] `missing_special_handlers` and diagnostics are counted.
- [ ] Registry tests cover registered and missing handlers.

**Verification:**
- [ ] `cargo test -p blockscope-entity-mesh special`

**Dependencies:** Tasks 6  
**Files:** `crates/entity-mesh/src/special.rs`,
`crates/entity-mesh/tests/special.rs`  
**Scope:** Small

### Task 14: Merge entity pages into the block mesh and wire non-streaming
`render`/`mesh`

**Description:** Add `EntityMesh::append_to`, build snapshots in `prepare_scene`,
merge textures, and use the combined mesh/textures/bounds for full-mesh output.

**Acceptance criteria:**
- [ ] `append_to` moves pages and updates pages/quads/vertices/layer stats.
- [ ] `prepare_scene` collects entity block states and item stacks, builds
      entity/item/text snapshots, and merges textures.
- [ ] `PreparedScene` carries `textures`, entity statistics, and `render_bounds`.
- [ ] `render` uses combined textures and render bounds.
- [ ] `mesh` OBJ/PLY include entity pages.
- [ ] A synthetic litematic with one entity renders a non-background pixel.

**Verification:**
- [ ] `cargo test -p blockscope-cli render_entities`
- [ ] `cargo test -p blockscope-cli mesh_entities`
- [ ] `cargo test -p blockscope-cli`

**Dependencies:** Tasks 3-13  
**Files:** `crates/entity-mesh/src/mesh.rs`,
`crates/cli/src/runtime.rs`, `crates/cli/src/commands/render.rs`,
`crates/cli/src/commands/mesh.rs`, `crates/cli/tests/*`  
**Scope:** Large; split `prepare_scene` and command wiring if needed

### Task 15: Wire streaming, combined textures, render bounds, and shared
`PreparedScene` consumers

**Description:** Make streaming output match full-mesh output and update
`video`/`serve` texture plumbing minimally.

**Acceptance criteria:**
- [ ] Entity pages are emitted after block pages with the combined texture set.
- [ ] `StreamTarget` and `StreamingRenderer` receive combined textures.
- [ ] Streaming and non-streaming PNGs match for a synthetic entity scene.
- [ ] `video` uses combined textures; `serve` cache bytes include them.
- [ ] `PreparedScene` consumers compile without falling back to
      `MaterialSnapshot.textures()`.

**Verification:**
- [ ] `cargo test -p blockscope-cli streaming_entities`
- [ ] `cargo test -p blockscope-video`
- [ ] `cargo test -p blockscope-cli`

**Dependencies:** Task 14  
**Files:** `crates/cli/src/runtime.rs`, `crates/cli/src/commands/render.rs`,
`crates/cli/src/video.rs`, `crates/cli/src/serve.rs`,
`crates/cli/tests/*`  
**Scope:** Medium

### Task 16: Export, document, goldens, real-jar checks, changelog, full gate

**Description:** Finalize public API, documentation, golden corpus, and the
workspace gate.

**Acceptance criteria:**
- [ ] `lib.rs` exports inputs, mesh, statistics, diagnostics, registry, and
      transform helpers.
- [ ] `docs/entity-mesh.md` documents geometry, transforms, kinds, billboards,
      texture merge, bounds, fallbacks, and testing.
- [ ] Golden OBJ/PLY/PNG files are synthetic and deterministic.
- [ ] Optional ignored real-jar tests load entity textures when
      `MINECRAFT_CLIENT_JAR` is set.
- [ ] `CHANGELOG.md` / `CHANGELOG.en.md` and `tasks/todo.md` are updated.
- [ ] No Minecraft assets or real `.litematic` files are added.

**Verification:**
- [ ] `cargo fmt --all --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo test --workspace`
- [ ] `cargo xtask check`
- [ ] `cargo xtask golden-update`
- [ ] `cargo xtask entity-coverage`

**Dependencies:** Tasks 1-15  
**Files:** `crates/entity-mesh/src/lib.rs`, `docs/entity-mesh.md`,
`CHANGELOG.md`, `CHANGELOG.en.md`, `tasks/todo.md`,
`crates/entity-mesh/tests/real_jar.rs`, golden fixtures  
**Scope:** Medium

## Risks and Mitigations

| Risk | Impact | Mitigation |
| ---- | ------ | ---------- |
| Box UV orientation differs from vanilla | Textures appear flipped | Golden tests for all six faces on non-cubic boxes; mirror/inflate coverage |
| Yaw/pitch composition differs | Entities face the wrong way | Synthetic yaw/pitch golden; cross-check with vanilla `180 - yaw` convention |
| Part hierarchy double-applies pivots | Limbs detach | Unit tests with nested pivots and rotations; compare box centers |
| Billboard projection changes block output | Golden regressions | `BillboardMode::None` default; byte-identical block tests |
| GPU billboard fallback surprises users | Slower renders | Report `backendUsed = cpu`; document the fallback |
| Texture merge shifts IDs | Wrong textures on blocks/items | Offset tests plus PNG golden with material and entity textures |
| Camera bounds override changes framing | Existing renders move | `None` default; compare block-only PNGs |
| Entity pages break streaming order | Different PNG or artifacts | Streaming/non-streaming PNG parity test |
| Text display transform is wrong | Text mirrored or off-center | Vanilla 0.025 formula plus golden; adjust in one helper |
| Special handlers remain empty | Item frames with chests lack geometry | Diagnostics and red coverage gate; handlers in later modules |
| CLI integration is broad | Many commands regress | Shared `prepare_scene`; full workspace gate; command tests |

## Open Questions

None. The spec defaults were approved: `Quad.billboard` with CPU projection and
GPU fallback, `TextureSet::append`, `RenderOptions.render_bounds`, `Fixed` item
attachments, descriptors-only specials, painting front/back first, and vanilla
text-display origin.

## Parallelization Notes

- Tasks 1-3 are independent and can run in parallel.
- Task 4 needs Task 1; Task 5 needs Task 4; Task 6 needs Tasks 4-5.
- Task 7, 8, and 9 can run in parallel after Task 6.
- Task 10 needs Tasks 7-9; Task 11 needs Task 10; Task 12 needs Tasks 6-8 and 11.
- Task 13 can run alongside Tasks 7-12.
- Task 14 needs Tasks 3-13; Task 15 needs Task 14.
- Task 16 is last.
