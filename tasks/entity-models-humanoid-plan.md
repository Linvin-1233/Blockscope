# Implementation Plan: entity-models-humanoid

**Status:** In progress; baked-layer humanoid data and verification are implemented  
**Spec:** `tasks/entity-models-humanoid-spec.md`  
**Capability map:** `tasks/entity-rendering-capability-map.md`

## Overview

Replace the humanoid seed families with exact adult/baby geometry for every
humanoid entity in the 1.20–1.21.11 and 26.1–26.3 union. The work is split into
four layers:

1. A generic conditional-texture selector in the catalog and material layer.
2. A local `javap`-based model audit/extract tool in `xtask`.
3. Per-subfamily exact model data and variant rules.
4. Coverage, golden, real-jar, and documentation gates.

The existing `entity-mesh` pipeline, item attachments, text rendering, and
coverage command stay unchanged except for optional texture slots and the
audit/extract commands.

## Architecture Decisions

- Keep model data in `blockscope-entity` JSON; do not add a new runtime crate
  for humanoid geometry. The registry remains the single source of truth.
- Add `textureSelectors` to `PartsVariant` instead of multiplying villager
  variants by profession/type/level. Selector results participate in the
  material key so cached materials never cross professions.
- Represent an absent optional texture explicitly. `EntityTexture.optional`
  distinguishes "no texture in this state" from "known entity, missing file".
- Build the audit tool on `javap -c -p` text. It is a local verification tool;
  CI does not require a JDK or a client jar. The extractor prints candidate
  JSON to stdout and never writes the repository.
- Use separate families for adult and baby geometry. Do not approximate baby
  models with a uniform scale unless the source version only used scale.
- Use disjoint `EntityType` version ranges for 1.20–1.21.11 vs 26.1–26.3
  entries when geometry, texture size or texture paths differ.
- Keep `minecraft:player` out of scope. `minecraft:mannequin` is a decoration
  entity and is covered with offline default skins/profile names.

## Task List

### Phase 1: Shared Catalog and Material Delta

- [ ] Task 1: Add `textureSelectors`, optional texture slots, validation, keying,
      and resolver tests.
- [ ] Task 2: Add per-part scale bindings only if the extracted pose data needs
      them; otherwise document why entity-scale is sufficient.
- [ ] Task 3: Split humanoid data files, extend the embedded include list, and
      keep schema validation deterministic.
- [ ] Task 4: Add `xtask model-audit` and `model-extract` commands with a
      `javap` parser and comparator.

#### Checkpoint 1: Shared Delta

- [ ] Villager selector fixtures resolve unique material keys per type,
      profession, and level.
- [ ] Optional level 0 slot emits no geometry and no missing-texture diagnostic.
- [ ] Invalid selector slot/case/path fails catalog loading.
- [ ] `cargo test -p blockscope-entity -p blockscope-material` passes.
- [ ] `cargo xtask check` passes.

### Phase 2: Standard Humanoid and Undead

- [ ] Task 5: Implement the exact standard humanoid adult family: head, hat,
      body, jacket, arms, sleeves, legs, pants, pivots, rotations, UVs.
- [ ] Task 6: Implement zombie, husk, drowned, zombified piglin, and their baby
      families; add drowned outer layers.
- [ ] Task 7: Implement zombie villager adult/baby families and profession
      selector paths.
- [ ] Task 8: Implement skeleton, stray, bogged, parched, and wither skeleton
      families, including overlays and versioned texture sizes.

#### Checkpoint 2: Undead

- [ ] Every undead variant has a reviewed family and texture selector.
- [ ] Zombie arms, drowned outer layer, skeleton overlays, and baby geometry
      match the jar audit.
- [ ] Synthetic PNG goldens cover adult/baby and overlay cases.
- [ ] Coverage reports zero humanoid undead gaps.

### Phase 3: Villagers, Illagers, Piglin, Giant, Mannequin

- [ ] Task 9: Implement villager and wandering trader adult/baby families and
      all type/profession/level selectors.
- [ ] Task 10: Implement pillager, vindicator, evoker, illusioner, and witch
      families and static arm poses.
- [ ] Task 11: Implement piglin, piglin brute, and zombified piglin families and
      baby geometry.
- [ ] Task 12: Implement giant with explicit renderer scale.
- [ ] Task 13: Implement mannequin wide/slim geometry, default skins, offline
      profile names, hidden layers, and pose.
- [ ] Task 14: Wire hand/armor attachments and static pose rules for all
      humanoid families.

#### Checkpoint 3: Full Humanoid

- [ ] Every humanoid entity and geometry variant has a reviewed family.
- [ ] Villager/zombie villager selector cases cover all original values.
- [ ] Mannequin renders wide/slim default skins without network access.
- [ ] Attachments render hands and four armor slots at the correct part.
- [ ] Humanoid coverage is fully green.

### Phase 4: Verification and Release

- [ ] Task 15: Add golden PNG/OBJ fixtures for each humanoid subfamily.
- [ ] Task 16: Add real-jar audit and texture-loading tests behind
      `MINECRAFT_CLIENT_JAR`.
- [ ] Task 17: Update docs, changelog, coverage output, and full gate.
- [ ] Task 18: Final spec/plan review and handoff to `entity-models-animal`.

#### Checkpoint 4: Complete

- [x] `cargo xtask entity-model-audit --jar <jar> --libraries <dir>` is green
      for all mapped humanoid families.
- [ ] `cargo xtask entity-coverage --require-complete` reports no humanoid gaps.
- [ ] `cargo fmt --all --check` passes.
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` passes.
- [ ] `cargo test --workspace` passes.
- [ ] `cargo xtask check` passes.
- [ ] Human review before `entity-models-animal`.

## Tasks

### Task 1: Add `textureSelectors`, optional slots, validation, keying, and resolver tests

**Status:** Done.

**Description:** Extend `PartsVariant` and the entity material layer so NBT can
select texture paths per slot without multiplying geometry variants.

**Acceptance criteria:**
- [x] `PartsVariant.textureSelectors: Vec<TextureSelector>` parses camelCase
      JSON and defaults to empty.
- [x] `TextureSelector { slot, source, cases, default }` validates slot range,
      non-empty keys, unique keys, and a valid `NbtPath`.
- [x] `default: null` marks the slot optional and absent for that entity.
- [x] Scalar NBT values match case keys after namespace stripping.
- [x] `EntityTexture.optional` is set for selector-driven absent slots.
- [x] `EntityMaterialKey` includes resolved selector paths.
- [x] `parts.rs` skips boxes that reference optional absent slots without
      incrementing `missing_textures`.
- [x] Missing selector paths still fall back to neutral gray for known entities.
- [x] Existing fixed-texture variants are byte-identical.

**Verification:**
- [ ] `cargo test -p blockscope-entity selector`
- [ ] `cargo test -p blockscope-material entity`
- [ ] `cargo test -p blockscope-entity-mesh parts`

**Dependencies:** none  
**Files:** `crates/entity/src/variant.rs`, `crates/entity/src/catalog.rs`,
`crates/material/src/entity/types.rs`, `crates/material/src/entity/catalog.rs`,
`crates/entity-mesh/src/parts.rs`  
**Scope:** Medium

### Task 2: Add per-part scale bindings if required

**Status:** Not needed for the 26.2 geometry. Baked root scale/offset is applied
while generating model data; per-part scale remains unimplemented.

**Description:** Add static per-part scale rules only if exact sleeping,
swimming, or special humanoid poses cannot be represented by rotations.

**Acceptance criteria:**
- [ ] `PoseRules.partScales` validates part names, finite positive values, and
      default `[1, 1, 1]`.
- [ ] `ResolvedPose` carries per-part scales; `parts.rs` applies them at the
      part pivot.
- [ ] If no humanoid model needs it, do not add the API; record the decision in
      the plan notes.

**Verification:**
- [ ] `cargo test -p blockscope-entity pose`
- [ ] `cargo test -p blockscope-entity-mesh pose`

**Dependencies:** Task 1  
**Files:** `crates/entity/src/pose.rs`, `crates/entity/src/resolve.rs`,
`crates/entity-mesh/src/parts.rs`  
**Scope:** Small

### Task 3: Split humanoid data files and extend the embedded include list

**Status:** Done. Entity files cover zombie/skeleton/villager/illager/piglin;
model files cover humanoid/zombie/skeleton/villager/illager/piglin/mannequin.

**Description:** Replace the single seed humanoid files with subfamily files so
each stays under 800 lines and reviews are isolated.

**Acceptance criteria:**
- [ ] `data/entities/humanoid/{zombie,skeleton,villager,illager,piglin,misc}.json`
      load through `EntityCatalog::builtin`.
- [ ] `data/models/humanoid/{humanoid,zombie,skeleton,villager,illager,piglin,mannequin}.json`
      load through the model loader.
- [ ] Duplicate family ids and overlapping version ranges still fail.
- [ ] The old seed entries are removed only after their replacements exist.
- [ ] Coverage output lists the new files' families.

**Verification:**
- [ ] `cargo test -p blockscope-entity schema`
- [ ] `cargo test -p blockscope-entity coverage`
- [ ] `cargo xtask entity-coverage`

**Dependencies:** none  
**Files:** `crates/entity/src/catalog.rs`, `crates/entity/data/**`  
**Scope:** Small

### Task 4: Add `xtask entity-model-dump` and `entity-model-audit`

**Status:** Done for the humanoid family map. Dump, baked-layer extraction,
Y-up normalization, and the comparator are implemented; all 50 mapped
humanoid/animal/monster families pass against the 26.2 client jar.

**Description:** Implement a local Java reflection dumper and a Rust audit
wrapper for `LayerDefinition` model classes.

**Acceptance criteria:**
- [x] `xtask/tools/ModelDump.java` invokes `createBodyLayer` / `createMesh`
      and reads `LayerDefinition`, `MeshDefinition`, `PartDefinition`,
      `PartPose`, `CubeDefinition` private fields.
- [x] `cargo xtask entity-model-dump --jar <jar> --class <name> --libraries <dir>`
      compiles the helper on demand and prints deterministic raw JSON.
- [x] `cargo xtask entity-model-layer --jar <jar> --layer <FIELD> --libraries <dir>`
      dumps baked `ModelLayers` entries, including baby transforms and overlays.
- [x] Library jars are supplied by the caller; the tool does not download or
      commit them.
- [x] `cargo xtask entity-model-audit` normalizes the dump to Y-up/feet-0 and
      compares texture size, part tree, pivots, rotations, boxes, UVs, inflate,
      and mirror.
- [x] Mismatches exit non-zero; unsupported classes report a clear diagnostic.
- [x] No jar bytes, Java source, or texture data are written to the repo.

**Verification:**
- [x] `cargo test -p xtask model_audit`
- [x] `cargo xtask entity-model-dump --jar <jar> --class net.minecraft.client.model.HumanoidModel --method createMesh --libraries <dir>`
- [x] `cargo xtask entity-model-layer --jar <jar> --layer VILLAGER --libraries <dir>`
- [x] `cargo xtask entity-model-audit --jar <jar> --libraries <dir>` (50 families)

**Dependencies:** Task 3  
**Files:** `xtask/src/model_audit.rs`, `xtask/src/main.rs`,
`xtask/src/tasks.rs`, `xtask/Cargo.toml`  
**Scope:** Large; split parser and comparator if needed

### Task 5: Implement the exact standard humanoid adult family

**Status:** Done for 26.2; generated from the baked `ZOMBIE` layer. Comparator
and golden remain.

**Description:** Replace `biped_seed` with the exact `HumanoidModel` base mesh.

**Acceptance criteria:**
- [x] Head, hat, body, right/left arm, right/left leg exist with exact pivots
      and boxes.
- [x] Hat uses the correct inflate and default visibility.
- [x] Texture size is 64x64 for the standard humanoid texture.
- [x] Zombie 26.1+ uses the family; armor stand and other families can reuse it.
- [ ] Audit reports no differences for the 26.2 class.

**Verification:**
- [x] `cargo test -p blockscope-entity humanoid`
- [ ] `cargo xtask entity-model-audit --family humanoid_adult`
- [x] Real-jar zombie test asserts 7 boxes, 42 quads and zero missing textures
- [ ] Synthetic OBJ golden with one humanoid

**Dependencies:** Tasks 1, 3, 4  
**Files:** `crates/entity/data/models/humanoid/humanoid.json`,
`crates/entity/data/entities/humanoid/misc.json`,
`crates/entity/tests/*`  
**Scope:** Medium

### Task 6: Implement zombie, husk, drowned, and zombified piglin families

**Status:** Done for 26.2; generated from baked `ZOMBIE`, `HUSK`, `DROWNED`,
and `ZOMBIFIED_PIGLIN` layers. PNG goldens remain.

**Description:** Add exact adult/baby undead humanoid geometry and drowned
outer layers.

**Acceptance criteria:**
- [x] Zombie/husk/drowned/zombified piglin adult and baby families exist.
- [x] Zombie arm forward pose is a static part binding.
- [x] Drowned outer layer uses a second texture slot and matches the dump.
- [x] Baby textures select the baby texture path per version.
- [x] Missing outer-layer texture falls back without hiding the base body.

**Verification:**
- [x] `cargo test -p blockscope-entity-mesh --test real_jar -- --ignored`
- [x] `cargo xtask entity-model-dump --class net.minecraft.client.model.monster.zombie.DrownedModel --method createBodyLayer --deformation 0.25`
- [ ] PNG golden for adult and baby zombie

**Dependencies:** Task 5  
**Files:** `data/entities/humanoid/zombie.json`,
`data/models/humanoid/zombie.json`, tests  
**Scope:** Medium

### Task 7: Implement zombie villager families and selectors

**Status:** Done for 26.2; selector paths, level-0 optional slot, and material
key separation are covered by tests. PNG golden remains.

**Description:** Add exact zombie villager adult/baby geometry and villager
type/profession/level selector paths.

**Acceptance criteria:**
- [x] Adult and baby zombie villager families exist.
- [x] Type, profession, and level selectors use the zombie-villager texture
      directories.
- [x] Level 0 has no overlay geometry and no missing-texture diagnostic.
- [x] All 7 types and 14 professions are covered by cases.
- [x] Material keys differ for each resolved combination.

**Verification:**
- [x] `cargo test -p blockscope-material --test entity_selectors`
- [x] `cargo test -p blockscope-entity-mesh --test real_jar -- --ignored`
- [ ] Synthetic PNG golden for plains farmer level 3

**Dependencies:** Task 1, Task 6  
**Files:** `data/entities/humanoid/zombie.json`,
`data/models/humanoid/villager.json`, tests  
**Scope:** Medium

### Task 8: Implement skeleton family

**Status:** Done for 26.2; exact skeleton/stray/bogged/parched/wither-skeleton
families are generated from baked layers, including overlays and mushrooms.
PNG goldens and old-version review remain.

**Description:** Add exact skeleton, stray, bogged, parched, and wither
skeleton geometry and overlays.

**Acceptance criteria:**
- [x] Each skeleton id has its own family entry and texture size.
- [x] Stray and bogged overlays use separate texture slots.
- [x] Parched exists only in the 26.2+ range.
- [x] Wither skeleton uses its own texture size and geometry.
- [x] 1.20 and 26.2 texture-size differences are separate version entries.

**Verification:**
- [x] `cargo test -p blockscope-entity-mesh --test real_jar -- --ignored`
- [x] `cargo xtask entity-model-dump --class net.minecraft.client.model.monster.skeleton.BoggedModel`
- [ ] PNG golden for skeleton and stray

**Dependencies:** Task 5  
**Files:** `data/entities/humanoid/skeleton.json`,
`data/models/humanoid/skeleton.json`, tests  
**Scope:** Medium

### Task 9: Implement villager and wandering trader families

**Status:** Done for 26.2; adult/baby geometry, all selector cases, crossed
arms, and wandering trader are implemented. PNG golden remains.

**Description:** Add exact adult/baby villager geometry, type/profession/level
selectors, and wandering trader.

**Acceptance criteria:**
- [x] Villager adult/baby families include head, nose, body, robe, arms, legs,
      hat, hat_rim.
- [x] Type/profession/level selectors cover all original values.
- [x] Wandering trader uses its own texture and adult geometry.
- [x] Crossed-arm pose is a static part binding.
- [x] Baby villager uses baby geometry and baby texture.

**Verification:**
- [x] `cargo test -p blockscope-material --test entity_selectors`
- [ ] `cargo xtask entity-model-audit --entity minecraft:villager`
- [ ] PNG golden for plains librarian level 5

**Dependencies:** Task 1, Task 3, Task 4  
**Files:** `data/entities/humanoid/villager.json`,
`data/models/humanoid/villager.json`, tests  
**Scope:** Large

### Task 10: Implement illagers and witch

**Status:** Done for 26.2; crossed-arm illager and witch geometry are generated
from baked layers. Weapon-arm poses and PNG goldens remain.

**Description:** Add exact pillager, vindicator, evoker, illusioner, and witch
models with static arm poses.

**Acceptance criteria:**
- [x] Each illager id has its own texture and shared reviewed geometry family.
- [x] Crossed arms are a static model pose.
- [x] Witch nose, hat, and warts match the baked layer dump.
- [x] No family uses a generic humanoid approximation for illager geometry.

**Verification:**
- [x] `cargo test -p blockscope-entity-mesh --test real_jar -- --ignored`
- [ ] `cargo xtask entity-model-audit --entity minecraft:witch`
- [ ] PNG golden for evoker and witch

**Dependencies:** Task 5  
**Files:** `data/entities/humanoid/illager.json`,
`data/models/humanoid/illager.json`, tests  
**Scope:** Medium

### Task 11: Implement piglin families

**Status:** Done for 26.2; piglin, baby piglin, piglin brute, and zombified
piglin families are generated from baked layers. PNG goldens remain.

**Description:** Add exact piglin, piglin brute, and zombified piglin adult/baby
geometry.

**Acceptance criteria:**
- [x] Piglin ears, tusks, body, arms, and legs match the baked layer dump.
- [x] Adult/baby families use separate geometry and textures.
- [x] Piglin brute and zombified piglin use their own textures and poses.
- [x] Zombified piglin shares the zombie arm pose but keeps piglin geometry.

**Verification:**
- [x] `cargo test -p blockscope-entity-mesh --test real_jar -- --ignored`
- [x] `cargo test -p blockscope-entity converted_rotations_use_y_up_conventions`
- [ ] `cargo xtask entity-model-audit --entity minecraft:piglin`
- [ ] PNG golden for piglin and zombified piglin

**Dependencies:** Task 5, Task 6  
**Files:** `data/entities/humanoid/piglin.json`,
`data/models/humanoid/piglin.json`, tests  
**Scope:** Medium

### Task 12: Implement giant

**Status:** Done; uses the 26.2 `GIANT` baked layer with explicit scale 6 and
entity dimensions 3.6 x 12.0. PNG golden remains.

**Description:** Add the giant as zombie geometry with an explicit renderer
scale.

**Acceptance criteria:**
- [x] Giant uses a zombie-derived family without duplicating boxes.
- [x] Scale 6 is explicit in the variant and covered by a test.
- [x] Giant dimensions are 3.6 x 12.0 in the catalog.
- [x] No NBT mutation is required.

**Verification:**
- [x] `cargo test -p blockscope-entity giant_keeps_an_explicit_renderer_scale`
- [ ] PNG golden with a known reference size

**Dependencies:** Task 6  
**Files:** `data/entities/humanoid/misc.json`,
`data/models/humanoid/zombie.json`, tests  
**Scope:** Small

### Task 13: Implement mannequin

**Status:** Partial. Wide and slim player-style families exist and the entity
uses wide geometry with the offline Steve skin. Slim/profile selection, hidden
layers, and pose bindings remain.

**Description:** Add wide/slim player-style geometry and offline skin selection.

**Acceptance criteria:**
- [x] Wide and slim families exist with the correct arm dimensions.
- [x] Default wide skins load from `entity/player/wide/*.png`.
- [ ] Offline profile names select a matching default skin or diagnose and
      fall back.
- [ ] `HiddenLayers`, `Pose`, and `MainHand` affect static visibility/pose.
- [x] No network request is made.

**Verification:**
- [ ] `cargo test -p blockscope-entity-mesh mannequin`
- [ ] Synthetic PNG goldens for wide and slim
- [ ] Real-jar texture load test

**Dependencies:** Task 1, Task 5  
**Files:** `data/entities/humanoid/misc.json`,
`data/models/humanoid/mannequin.json`,
`crates/entity-mesh/src/special.rs`, tests  
**Scope:** Medium

### Task 14: Wire humanoid attachments and static poses

**Description:** Map hand and armor slots for all humanoid families and add
static pose bindings.

**Acceptance criteria:**
- [ ] All humanoid variants expose `HandItems[0..1]` and `ArmorItems[0..3]`
      attachments at the correct parts.
- [ ] Pose bindings cover zombie arms, villager/illager crossed arms, skeleton
      arms, piglin arms, and sleeping/swimming.
- [ ] Visible body parts hide attachments for hidden arms/legs.
- [ ] Missing item snapshots skip only that attachment and diagnose.
- [ ] Attachment transforms use model units once.

**Verification:**
- [ ] `cargo test -p blockscope-entity-mesh attachment`
- [ ] Synthetic armor-stand and zombie equipment goldens
- [ ] `cargo test -p blockscope-cli render_entities`

**Dependencies:** Tasks 5–13  
**Files:** `data/entities/humanoid/*.json`,
`data/models/humanoid/*.json`, `crates/entity-mesh/src/attachment.rs`, tests  
**Scope:** Medium

### Task 15: Add humanoid golden fixtures

**Description:** Add deterministic synthetic PNG/OBJ/PLY fixtures for each
humanoid subfamily.

**Acceptance criteria:**
- [ ] One PNG per subfamily: standard, zombie, skeleton, villager, illager,
      piglin, giant, mannequin.
- [ ] One OBJ/PLY humanoid fixture with known vertices and UVs.
- [ ] Adult/baby and overlay cases are represented.
- [ ] Golden updates are reproducible with `cargo xtask golden-update`.
- [ ] No real Minecraft assets are committed.

**Verification:**
- [ ] `cargo test -p blockscope-cli golden`
- [ ] `cargo test -p blockscope-render golden_png`
- [ ] `cargo xtask golden-update`

**Dependencies:** Tasks 5–14  
**Files:** `crates/cli/tests/golden/**`, `crates/render/tests/golden/**`  
**Scope:** Medium

### Task 16: Add real-jar humanoid audit tests

**Description:** Verify 26.2 humanoid geometry and textures when a jar is
available.

**Acceptance criteria:**
- [ ] Ignored test enumerates every humanoid family and runs the audit.
- [ ] Texture load reports zero missing for all 26.2 humanoid textures.
- [ ] Selector cases resolve to existing jar paths.
- [ ] Test is skipped with a clear message when `MINECRAFT_CLIENT_JAR` is unset.
- [ ] No jar bytes or textures are retained after the test.

**Verification:**
- [ ] `$env:MINECRAFT_CLIENT_JAR="fixtures/private/texture/26.2-Fabric.jar"; cargo test -p blockscope-entity --test real_jar -- --ignored`
- [ ] `$env:MINECRAFT_CLIENT_JAR="..."; cargo test -p blockscope-entity-mesh --test real_jar -- --ignored`

**Dependencies:** Task 15  
**Files:** `crates/entity/tests/real_jar.rs`,
`crates/entity-mesh/tests/real_jar.rs`  
**Scope:** Medium

### Task 17: Update docs, changelog, and coverage

**Description:** Document the exact humanoid data, selectors, audit workflow,
and remaining gaps.

**Acceptance criteria:**
- [ ] `docs/entity-catalog.md` documents `textureSelectors` and versioned
      humanoid entries.
- [ ] `docs/entity-mesh.md` documents optional slots, baby geometry, mannequin.
- [ ] `CHANGELOG.md` / `CHANGELOG.en.md` record the humanoid module.
- [ ] `tasks/todo.md` marks tasks and carries the remaining family modules.
- [ ] `cargo xtask entity-coverage` lists zero humanoid gaps.

**Verification:**
- [ ] `cargo xtask entity-coverage`
- [ ] `cargo xtask check`

**Dependencies:** Task 16  
**Files:** `docs/*`, `CHANGELOG*.md`, `tasks/todo.md`  
**Scope:** Small

### Task 18: Final review and handoff

**Description:** Re-read the spec, verify every success criterion, and hand off
the shared selector/audit tooling to `entity-models-animal`.

**Acceptance criteria:**
- [ ] All spec success criteria checked.
- [ ] No open questions remain or they are explicitly deferred.
- [ ] Animal plan can reuse `textureSelectors` and `model-audit` unchanged.
- [ ] Human review recorded.

**Verification:**
- [ ] Manual spec checklist
- [ ] `cargo xtask check`

**Dependencies:** Tasks 1–17  
**Files:** `tasks/entity-models-humanoid-spec.md`,
`tasks/entity-models-humanoid-plan.md`, `tasks/todo.md`  
**Scope:** Small

## Risks and Mitigations

| Risk | Impact | Mitigation |
| ---- | ------ | ---------- |
| `javap` parser cannot resolve helper methods | Some models need manual work | Report `unsupported`, require manual review; do not silently pass |
| 1.20 jars unavailable | Older geometry unverified | Record public source facts; use private 1.20 litematic for visual spot checks |
| Villager selector matrix is wrong | Wrong profession/level textures | Case tables sourced from jar paths; material-key tests for every value |
| Baby geometry approximated | Visual mismatch | Separate baby families; audit against `Baby*Model` classes |
| Optional level 0 slot treated as missing | Gray overlay at level 0 | `EntityTexture.optional` plus parts skip; regression test |
| Mannequin skin lookup needs network | Hang or wrong texture | Offline default skins only; diagnose unknown profiles |
| Data files grow past 800 lines | Hard reviews | Split by subfamily; one review per file |
| Audit tool output changes across JDKs | False mismatches | Parse stable `javap` mnemonics; pin expected format and test parser fixtures |
| Coverage counts texture selectors as variants | Bloated gate | Keep selectors out of variant count; validate case coverage separately |
| 26.2 model classes use new helper APIs | Extractor misses boxes | Start with standard humanoid and extend parser per subfamily |

## Open Questions

None. The approved defaults are: `textureSelectors`, offline mannequin skins,
public version facts plus manual review for 1.20–1.21.11, and a local `javap`
audit tool that never writes jar-derived assets into the repository.

## Parallelization Notes

- Tasks 1 and 3 can run in parallel.
- Task 4 needs Task 3 but can start with the standard humanoid class.
- Task 5 needs Tasks 1, 3, 4.
- Tasks 6, 8, 9, 10, 11 can run in parallel after Task 5, but they touch shared
  data files, so merge order is fixed: zombie → skeleton → villager → illager →
  piglin.
- Task 7 needs Task 6 and Task 9 selectors; Task 12 needs Task 6; Task 13 needs
  Task 5.
- Task 14 needs all geometry tasks.
- Tasks 15–18 are sequential after Task 14.
