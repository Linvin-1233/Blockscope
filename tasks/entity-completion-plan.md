# Implementation Plan: parallel entity completion

**Status:** Approved for incremental execution, 2026-11-13.

The user approved the animal/monster/misc specs and this separate plan location.
Preserve the historical `tasks/plan.md` and all existing uncommitted work.
Scope remains the approved 1.20–1.21.11 / 26.1–26.3 union; no visual approval is implied.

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
   Acceptance: no unsupported handlers counted complete; AI geometry verification and human
   visual sampling before reviewed=true; full union and block-entity gates remain mandatory.
   Verify: `cargo xtask check`, explicit ignored entity jar tests, version-specific audits,
   deterministic synthetic render fixtures and coverage report.
   Files: docs/tasks/changelog in separate small reviewable slices.

## Risks

- Dirty shared tree: no resets, commits, deletion or broad formatting by agents.
- Shared generator/auditor assumptions: independent final vertex/UV tests required.
- Missing historical jars: report blocked evidence; do not reuse 26.2 textures as proof.
- Large generated models: split by family, each file below 800 lines; test every batch.
- Some complex entities need public DSL extensions: pause that family and request integration.

Task status is tracked in `tasks/todo.md`; this plan does not claim all slices are complete.
