# Block-entity rendering inventory (26.2)

**Status:** historical inventory only. Typed block-entity geometry and details
remain separate modules. Approved completion contracts:
[models](block-entity-models-spec.md) and [details](block-entity-details-spec.md).
This document is not a current implementation audit or version-union coverage proof.

Source of truth: `fixtures/private/texture/26.2-Fabric.jar`
(`net/minecraft/client/renderer/blockentity/*`, inspected with `javap -p -c`).

## What Blockscope renders today

- Every block entity is drawn as its block-state model from the block mesher.
- `crates/entity-mesh/src/snapshot.rs` adds sign geometry and sign text
  (`crates/entity-mesh/src/sign.rs`, `crates/mesh/src/sign.rs`) for standing and
  wall signs, front and back, modern and legacy text.
- Nothing else reads block-entity NBT. The 2026-12-07 audit of the private
  corpus reports `unhandled_keys: {}` for `sign_test.litematic` only because
  that fixture contains signs; other block-entity types are not audited at all.

## Vanilla renderers present in 26.2

| Renderer | Block entities | Blockscope today | Missing detail |
| --- | --- | --- | --- |
| `StandingSignRenderer` / `HangingSignRenderer` / `AbstractSignRenderer` | standing, wall, hanging signs | standing and wall signs with text | hanging sign geometry and text |
| `ChestRenderer` | chest, trapped chest, ender chest, copper chests | block model only | lid angle from `Open`, paired chests, material variants |
| `ShulkerBoxRenderer` | shulker box (16 colours) | block model only | lid from `Peek`/open state, colour model |
| `BannerRenderer` | banner (16 colours) | block model only | pattern layers from `Patterns`, base colour |
| `SkullBlockRenderer` | skeleton/wither/zombie/dragon/player heads | block model only | head model, `profile` skin, `rotation` |
| `BedRenderer` | bed (16 colours) | block model only | bed-part geometry and colour |
| `DecoratedPotRenderer` | decorated pot | block model only | pot model, sherds from `sherds` |
| `ConduitRenderer` | conduit | block model only | shell/eye model and animation state |
| `BeaconRenderer` | beacon | block model only | beam from `Levels` |
| `BellRenderer` | bell | block model only | bell model and `shake` |
| `LecternRenderer` | lectern | block model only | book model from `Book` |
| `EnchantTableRenderer` | enchanting table | block model only | book model |
| `SpawnerRenderer` / `TrialSpawnerRenderer` / `VaultRenderer` | spawner, trial spawner, vault | block model only | inner entity/eject animation state |
| `CampfireRenderer` | campfire, soul campfire | block model only | item models from `Items` |
| `PistonHeadRenderer` | piston head (moving piston) | block model only | moving block entity geometry |
| `BrushableBlockRenderer` | suspicious sand/gravel | block model only | item from `item` |
| `ShelfRenderer` | shelf | block model only | item models from `items` |
| `CopperGolemStatueBlockRenderer` | copper golem statue | block model only | statue model |
| `TheEndPortalRenderer` / `AbstractEndPortalRenderer` / `TheEndGatewayRenderer` | end portal, end gateway | block model only | portal plane, gateway beam |
| `TestInstanceRenderer` | test instance (debug) | block model only | not a survival block entity |

## Consequences

1. Any litematic with chests, shulker boxes, banners, skulls, beds, lecterns,
   decorated pots, conduits, beacons, bells, campfires, shelves or end portals
   renders the block model without the block entity's own geometry or state.
2. The fixture audit cannot report this as a gap: it only inspects
   `region.entities`. A block-entity audit needs the same treatment the entity
   audit has (registry coverage plus per-type consumed NBT keys).
3. The gallery tool (`cargo xtask entity-gallery`) renders entity witnesses
   only; block entities need their own witness generator before any visual
   review can cover them.

## Suggested next slices (not started)

1. Block-entity registry coverage in `cargo xtask entity-coverage` and
   `entity-fixture-audit`, with an explicit consumed-key list per type.
2. Typed geometry for the highest-frequency types in real builds: chest,
   shulker box, banner, skull, bed, decorated pot, lectern.
3. Hanging signs, then the remaining renderers in the table above.
4. A block-entity witness gallery so the same human review flow applies.

No `reviewed` flag is set by this document; visual approval remains human.
