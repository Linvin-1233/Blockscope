# Implementation Plan: parallel entity completion

**Status:** Approved for incremental execution, 2026-11-13.

The user approved the animal/monster/misc specs and this separate plan location.
Preserve the historical `tasks/plan.md` and all existing uncommitted work.
Scope remains the approved 1.20–1.21.11 / 26.1–26.3 union; no visual approval is implied.

## Current checkpoint — 2026-12-27

Current implementation/test results, open version/state gaps and review entry are
recorded in `tasks/todo.md` under “Local evidence refresh”. Older checkpoints
below remain historical evidence, not the current implementation inventory.
Typed block-entity geometry/details, shared integration and static item handlers
are implemented for the documented scope; projected effects and explicit remaining
gaps are not complete. The final gate is still open.

Final visual acceptance is the user's, individually. New images, automatic
checks, initial inspection and baked-layer equality do not approve any unseen
version/state/variant. The current review index is
`renders/entity-review-batch-2026-12-26-r1/index-r4.html`; every new item is pending.
Do not start Rust file grouping or reorganize retained outputs in this task.

## Dependencies and ownership

Catalog consistency → independent final-mesh/UV checks and dropped-item integration →
family batches → version/visual/integration gates. Unsupported transforms must be
reported, not silently approximated. Parent owns includes, public types, shared
registration, task status and integration. Agents own explicitly assigned files.

## Tasks

1. Restore catalog model references (monster agent, parent integrates includes).
   Acceptance: every referenced family exists; no existing records removed; reviewed=false.
   Verify: `cargo test -p blockscope-entity --test schema`, model-specific tests.
   Files: monster family JSON batches (at most five per slice), parent catalog includes.
2. Correct inflated box UVs and retain zero-thickness faces (geometry agent).
   Acceptance: tests fail first, UVs use undeformed dimensions, planes have finite valid faces.
   Verify: `cargo test -p blockscope-entity-mesh --test geometry` and library tests.
   Files: geometry.rs and dedicated geometry tests only; root-scale UV separation remains follow-up.
3. Connect dropped items (item agent, parent integrates registration).
   Acceptance: builtin minecraft:item resolves Item, Item NBT collected and rendered with ground;
   old/new stack tests, deterministic copy layout and bounds; explicit unsupported special diagnostics.
   Verify: dedicated dropped_items tests and item tests.
   Files: item.rs, dropped_items.rs, staged misc registration entry; parent merges misc.json.
4. Harden audit (parent).
   Acceptance: extra parts/slots rejected; unsupported part/UV scale fails closed; negative tests.
   Verify: `cargo test -p xtask` and local layer audit with explicit libraries.
   Files: model_audit.rs and extracted tests as needed.

### Checkpoint A

Builtin catalog loads, focused tests pass; run entity/material/entity-mesh tests
and investigate failures without deleting or weakening assertions.

5. Complete land animals in family-sized slices (animal agent after public contracts stabilize).
   Acceptance: actual saved Age semantics, variants/materials/baby geometry; no unverified version claims.
   Verify: per-family resolve/material/mesh tests plus available jar audit.
   Files: at most five dedicated animal data/test files per slice; parent registration.
6. Complete mounts/aquatic, humanoid attachments, vehicles/projectiles and special entities
   as separately assigned family-sized slices under the approved module specs.
   Acceptance/verification: same per-slice NBT → mesh, texture, exact geometry and version checks.
   Files: dedicated family JSON/tests; shared API changes require parent coordination.
   Detailed subtasks must be recorded before each batch, not generated in one giant edit.

### Checkpoint B

Update explicit version inventory, run real-jar tests for every implemented branch;
all unverified versions and visual samples remain incomplete.

7. Integration and handoff.
   Acceptance: no unsupported handlers counted complete; geometry verification and the user's
   individual final visual approval before reviewed=true; full union and block-entity gates remain mandatory.
   Verify: `cargo xtask check`, explicit ignored entity jar tests, version-specific audits,
   deterministic synthetic render fixtures and coverage report.
   Files: docs/tasks/changelog in separate small reviewable slices.

### Local visual acceptance slice (2026-12-07)

Continue the existing visual/integration gate with the supplied
`fixtures/private/entity_test` corpus. Use the real CLI preparation/render path,
version-matched local jars, CPU exact projection, transparent background, flat
lighting, and five fixed views. Keep all private inputs and generated images out
of git. A generated report is a candidate, never visual approval.

1. Add an explicit corpus manifest with expected data versions, entity/block-entity
   counts and jar names. Validate inputs and reject empty or mismatched corpora.
2. Add `cargo xtask entity-visual-report`: inspect, catalog/texture audit, render,
   and write a local HTML/JSON evidence report. Record input/jar/binary hashes,
   camera settings, diagnostics and the observed ID/variant inventory.
3. Compare a subsequent candidate against a previous report using decoded RGBA;
   fail on missing/incompatible evidence or changed pixels and emit diff images.
   Do not update baselines or `reviewed` automatically.
4. Run all five supplied fixtures, inspect the images, record concrete gaps, and
   run focused tests plus `cargo xtask check`. Original-client screenshots remain
   required before visual approval; local regressions alone cannot establish it.

Verification: corpus validation, context mismatch, missing-image, pixel/alpha
drift and HTML escaping tests; real five-fixture candidate and repeat comparison.
Implementation belongs in `xtask/src/entity_visual*`, its explicit JSON data,
and `docs/entity-visual-acceptance.md`; preserve the existing incomplete plan.

### Pillager crossbow attachment slice (2026-12-07)

Continue the approved humanoid attachment work for the reported missing
pillager crossbow. Add an optional item attachment context (default remains
FIXED); third-person left/right contexts use the original hand-layer matrix,
the corresponding arm transform, renderer scale and world placement. Keep
crossbow attachment selection in the pillager catalog, supporting both saved
equipment formats, either hand, handedness and nonempty stacks. Prefer modern
equipment when present. Derive static loaded arrow/firework model selection
from saved item data; do not infer charging or attack animation.

1. Verify and test item display matrix order and static charge selection.
2. Extend the attachment context contract without changing existing defaults;
   reuse the concurrent humanoid task's per-entity resolved equipment attachments
   and add independent pillager NBT-to-final-mesh regressions.
3. Check missing resources explicitly, render all eight extracted real pillagers
   and the full private corpus, then run workspace tests/Clippy/scoped formatting
   and the existing full gate. Keep private evidence ignored and reviewed=false.

### Full completion slices (2026-12-26)

The user approved block-entity-models, block-entity-details and entity-integration
specifications, including offline profiles, independent switches, render reports
and protocol 5. Preserve this plan location and the historical tasks/plan.md.

Dependencies: exact state/base geometry → shared preparation/detail composition →
CLI/service/Worker integration → targeted and original-client visual gates.

1. Animal saved state/equipment: own animal state helpers, dedicated model data
   and tests. Acceptance: real saved stacks, age/pose/armor/saddle branches and
   version evidence. Verify animal catalog/material/final-mesh tests.
2. Humanoid saved state: own equipment/armor/humanoid-state helpers and tests.
   Acceptance: correct per-renderer hand poses, armor-stand angle convention,
   offline mannequin selection and visibility preserving equipment.
   Verify saved-state, hand/armor and final-mesh regressions.
3. Block-entity base geometry: own mesh/material type families and tests.
   Acceptance: exact geometry/UV/facing, one base-layer owner, correct occlusion;
   no NBT record required for base shapes. Verify synthetic packs and jar layers.
4. Block-entity details: own entity-mesh detail modules and tests.
   Acceptance: ordered patterns, saved visible items/text/skins/books, bounded
   preparation and construction; no duplicate ordinary sign text.
   Verify NBT-to-final-mesh cases and cumulative resource limits.
5. Shared preparation: parent owns entity-mesh preparation API and registration.
   Acceptance: one library path collects resources, builds optional entity/detail
   layers and returns textures/bounds/statistics/diagnostics without cloning Scene.
   Verify switch combinations and budget errors in dedicated integration tests.
6. CLI/service and Worker adapters depend on 5; independently own their adapter
   files/tests after the provider contract is fixed. Acceptance: default inclusion,
   opt-out switches, protocol/cache/report synchronization, bounded Worker output.
   Verify each consumer's narrow tests and wasm static checks.
7. Parent integrates all slices, runs the impacted tests and local isolated
   renders, updates coverage/version evidence and reports every unmet visual gate.
   No automatic reviewed flags, baseline updates, weakened checks or asset commits.

Shared detail hook: append_block_entity_details takes Scene, AssetSource,
ItemSnapshot, optional TextSnapshot, mutable EntityMesh and EntityMeshLimits.
It prepares resources before geometry emission and preserves existing texture IDs.
Additional item collection and streaming detection are provided by the same module.
Base geometry remains in mesh/material catalogs; details do not redraw it.

Files are assigned by module; split family batches and new files below 800 lines.
Run narrow checks only after final edits, then integrate and verify consumers.

## Risks

### Overnight completion and automatic import (2026-12-07)

The user explicitly requests autonomous completion and local images for next-day
review. Continue the approved capability map/specs; preserve all existing edits.
Human visual approval remains a later review and is never generated by CI.

**Status 2026-12-08:** executed. The saved-state slices for animals, monsters
and humanoids landed with jar-verified regressions, the automatic JAR
discovery/model-configuration pipeline and its scheduled/manual workflow are
verified end to end, and fresh review images were generated. Remaining gaps are
listed in `tasks/todo.md` with the evidence each one needs; block-entity typed
geometry is inventoried in `tasks/block-entity-inventory.md` and remains
unstarted. No `reviewed` flag was set.

1. Animal agent: packed fish variants, saved animal poses and visible overlays.
   Verify NBT selectors, material tints and final geometry with focused tests and
   local JAR evidence. Parent integrates shared semantic state/contracts.
2. Humanoid agent: saved equipment, mannequin selection and static poses.
   Verify both saved equipment formats and exact attachment transforms; retain
   the existing pillager work. Parent owns shared API integration.
3. Automation agent: deterministic JAR registry/layer discovery and model-config
   candidates, tests and a scheduled/manual CI workflow. Preserve existing
   records, emit explicit unsupported cases, retain reviewed=false, and never
   commit game assets or silently install unverified approximations.
4. Parent: remaining misc/special rendering, block-entity detail inventory,
   integration, full workspace gates and a fresh all-ID/variant image report.
   Split each discovered gap into a small tested slice before implementation.

Checkpoint: focused suites and real-JAR checks before generating final images;
then cargo xtask check, workspace build, opt-in entity JAR tests and a read-only
review of the final diff. Report any unmet acceptance criteria explicitly.

- Dirty shared tree: no resets, commits, deletion or broad formatting by agents.
- Shared generator/auditor assumptions: independent final vertex/UV tests required.
- Missing historical jars: report blocked evidence; do not reuse 26.2 textures as proof.
- Large generated models: split by family, each file below 800 lines; test every batch.
- Some complex entities need public DSL extensions: pause that family and request integration.

Task status is tracked in `tasks/todo.md`; this plan does not claim all slices are complete.
