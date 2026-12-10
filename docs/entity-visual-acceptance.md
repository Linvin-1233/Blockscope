# Entity visual acceptance

`cargo xtask entity-visual-report` turns the local private corpus into repeatable
CLI renders, a catalog/texture audit, and an HTML/JSON evidence report. It also
compares subsequent renders against an earlier candidate using decoded RGBA.
It does not approve visual correctness or change any `reviewed` flag.

## Run the supplied corpus

From the repository root in PowerShell:

```powershell
cargo build --release -p blockscope-cli
cargo xtask entity-visual-report --bin target/release/blockscope.exe `
  --output renders/entity-review-first
```

The explicit inventory is `xtask/data/entity_visual_cases.json`. Defaults read
fixtures from `fixtures/private/entity_test` and jars from
`fixtures/private/texture`. Override these with `--fixtures <dir>`, `--jars <dir>`,
or supply a separate `--cases <json>`. Use `--size 512` for a smaller preview;
the default is 1024, with an allowed range of 64–4096. Use a fresh, empty output
directory on every run so previous evidence is preserved.

| Case | Data version | Entities | Block entities | Jar |
| --- | ---: | ---: | ---: | --- |
| `entities-1-20-1` | 3465 | 120 | 0 | 1.20.1 |
| `signs-1-20-1` | 3465 | 0 | 4 | 1.20.1 |
| `magma-cube-sizes` | 4790 | 3 | 0 | 26.2 |
| `dropped-item-stress` | 3465 | 196147 | 0 | 1.20.1 |
| `shulker-farm` | 3465 | 6 | 12 | 1.20.1 |

The manifest pins expected versions and counts; changed fixtures must be
explicitly investigated and the manifest updated. Missing inputs, empty or
duplicate case inventories, unsafe file names, and mismatched counts fail.
The command uses forced parser/mesh limits because the supplied item stress
fixture exceeds the ordinary limits. Run it on a machine with sufficient memory.

## Isolated catalog witnesses

`cargo xtask entity-gallery` renders one synthetic entity per catalog variant
through the real CLI, so a subject is never hidden by a surrounding structure:

```powershell
cargo build -p blockscope-cli
cargo xtask entity-gallery --bin target/debug/blockscope.exe `
  --jar fixtures/private/texture/26.2-Fabric.jar --data-version 4903 `
  --output renders/entity-gallery-check --id minecraft:bat
```

Each sample writes `sample.litematic`, `audit.json` and `render.json` with their
stderr logs, and `view-0.png`, `view-90.png`, `view-225.png` (CPU exact, one
thread, flat lighting, transparent background, supersample 1). Painting variants
produce one sample per motive. `report.json` records `visualApproval:
"pending-human-review"`, the data version, the JAR and CLI binary SHA-256, the
witness NBT, the audit's missing textures and the render statistics; `index.html`
links every view next to its saved data.

A variant predicate that cannot be witnessed is recorded as an error sample
instead of silently rendering the default variant, and any failed sample makes the
command exit nonzero. The output directory must be empty so previous evidence is
preserved. The gallery never changes a `reviewed` flag and does not prove that a
model matches the original client.

A whole-catalog run at data version 4903 produced 377 samples: 372 rendered and
5 recorded as errors. The five are the variants whose predicate contains a
negation (`minecraft:bee` `angry`, `angry_baby`, `angry_nectar`,
`angry_nectar_baby` and `minecraft:tropical_fish` `kob_packed`). The witness
builder refuses to invent a value for a negated predicate, so those variants stay
unreviewed until an explicit witness exists; every other sample carries its
`audit.json`, `render.json` and three views.

## Evidence and comparisons

Open the generated `index.html`. Each case has five views (yaw 0, 90, 180, 270,
45 degrees, elevation 20 degrees), using CPU exact projection, one thread,
flat lighting, transparent background and supersample 1. The camera fits each
scene independently. The report links to:

- `inspect.json`: actual input version, counts, bounds, and parser diagnostics.
- `audit.json`: observed IDs/variants, unknown IDs, version/variant fallbacks,
  selector gaps, missing entity textures, and unconsumed NBT keys.
- `render.json`: actual CLI render statistics for every view.
- `*-command.json` and `*.stderr.txt`: replay arguments and diagnostics.
- `report.json`: case/input/jar hashes, render settings, CLI binary hash/version,
  audit-tool hash, image pixel hashes, and comparison results.

Compare a new candidate against the previous one:

```powershell
cargo xtask entity-visual-report --bin target/release/blockscope.exe `
  --output renders/entity-review-next --baseline renders/entity-review-first
```

Input, jar, corpus-case contract and camera settings must match. Baseline images
must exist and match their recorded pixel hashes. The tool compares decoded
pixels rather than PNG compression bytes; any RGBA change fails the regression
check. Changed images receive a `diff-<yaw>.png` (pink pixels on black) and an
expandable previous-candidate preview in the report. Blank/wrong-sized images,
render failures, and catalog/texture audit gaps also cause a nonzero exit code.
The report is still written for diagnosis. Unconsumed NBT keys are reported
separately because they include both harmless simulation state and real visual
gaps; they are not silently classified as visually correct.

An identical repeat is evidence of determinism and a future regression baseline.
It is not independent proof that the original model, pose or texture is correct.
The baseline is never updated by this command or by `golden-update`.

## Initial local results (2026-12-07)

Both runs of the five supplied fixtures completed: 25 views per run, 196276 entity
instances and 16 block entities. All 25 decoded RGBA images matched exactly.
The observed 12 entity IDs are armor stand, boat, creeper, fox, goat, item, llama,
magma cube, minecart, pillager, snow golem and zombified piglin. There were no
unknown IDs, version/variant fallbacks, uncovered selectors or missing entity
textures. This audit does not establish complete item/block texture coverage.
The separate CLI dropped-item suite also passed all three tests, including the
private stress fixture and its texture-color checks.

Image inspection and NBT audit identified limits of these samples:

- The general 120-entity fixture contains overlapping entities and glass. Scene
  views cannot prove visibility or correctness of every individual entity.
- The three magma-cube sizes appear distinct in the rendered output; original
  client comparison is still required to approve proportions and UV direction.
- Despite its name, the shulker-farm fixture contains no shulker entity. Its six
  entities are one armor stand, two boats, two minecarts and one snow golem, many
  hidden by the structure. It cannot provide shulker visual acceptance.
- The initial sign output used a generic vertical plank and omitted text. This
  was a visual failure despite the successful catalog audit and deterministic
  repeat. Zero ordinary entities in this fixture is expected.
- The audit lists saved fox poses, goat horns, hand/armor items, armor-stand
  invisibility and other unconsumed fields. Some are visual gaps, others are
  simulation/metadata; all need explicit classification rather than blanket
  acceptance. Counts of unconsumed `(entity ID, key)` pairs are 65, 0, 12, 1, 11
  respectively in the table order above.

## Pillager arm correction (2026-12-07)

The eight pillagers in the general fixture all carry crossbows. The shared
illager model previously selected crossed arms, whose atlas region is fully
transparent in the pillager texture, and omitted the independent arms entirely.
Pillagers now select independent neutral arms when empty-handed or the original
static crossbow-hold angles when either saved hand carries a nonempty crossbow.
Both `HandItems` and `equipment.mainhand/offhand` formats are read. Arm pitch
follows head pitch; transient charging, attack and celebration animations are
not inferred from a static save. Held item geometry remains a separate gap.

Illager geometry now retains unscaled model pixels so box dimensions unfold
the correct UVs; the entity variant applies the renderer's 0.9375 scale. Default
illager poses hide the hat and independent arms; the illusioner enables its
hat, while pillager state enables its independent arms. Other illagers keep
their crossed-arm rest pose. Villager/witch family geometry is a separate check.

Image inspection also exposed a shared UV error: raw Y-down `Cube.DOWN` becomes
the normalized top face, but the atlas caps had not been exchanged. Top/bottom
vertex UV tests now verify the original polygon mapping, including mirrored
and inflated boxes. This intentionally changes cap pixels in other families.
The existing rectangle tests are corrected to that independent vertex oracle.

Regressions cover old/new equipment, either hand, empty/non-crossbow stacks,
head pitch, exact crossed/independent arm vertices and UVs, default hat
visibility and validation of fixed hidden-part names. Reports remain pending
original-client visual references; no `reviewed` flags are changed. An NBT key
marked consumed for pose selection does not prove complete equipment rendering.

The local candidate report is
`renders/entity-visual-pillager-fix-2026-12-07/index.html`; isolated views live in
`renders/arm-review/index.html`. All 25 views rendered and passed catalog/texture
audit. Comparison against the sign-fix candidate intentionally reports changes
in 11 views: all five general-entity views, all five magma-cube cap views and
eight pixels in one farm view. Signs and dropped-item stress are unchanged.
The regression command therefore exits nonzero; its old candidate is retained.
Workspace tests pass (957 passed, 13 ignored), as does the explicit 26.2 real-jar
humanoid test and workspace Clippy. The full gate still stops at unrelated
supervise/view-validation formatting. These results do not grant visual approval.

## Complete visual approval

The subsequent regular-sign fix replaces the plank with correctly placed boards
and standing posts, uses the legacy 64x32 sign atlas, and reads front/back or
legacy `Text1`–`Text4` NBT. It includes dyed text, glowing outlines and first-line
clipping at 90 font pixels. Rendering now retains block-entity NBT by default;
`--ignore-block-entity-nbt` explicitly disables those details and reduces parsing
memory for container-heavy files. CLI streaming is disabled for sign text; an
explicit service stream request is rejected. Hanging signs remain separate.

The corrected private sample is also rendered at yaw 225 to make all four fronts
visible (`renders/sign-fixed-225.png`). Initial image baselines remain historical
evidence; corrected output must differ and must not be approved just because a
repeat matches. Geometry, atlas UV, modern/legacy front/back text, explicit NBT
skip, line clipping and ordinary/streaming service behavior have regression tests.

For each declared version/family/variant, capture an independent original-client
reference with matching NBT, resource version, orientation and controlled pose.
Compare geometry, proportions, UV direction, texture/overlay selection, static
pose, transparency and attachments. Use isolated entity views when the source
structure obscures the subject. Compare shapes and texture landmarks across
renderers; differing lighting/projection makes whole-image exact comparison
unsuitable for original-client screenshots.

Record the reference, review result and covered version/variant scope. Only set
`reviewed=true` after the geometry/UV/static-pose checks and human visual sampling
required by `tasks/entity-completion-plan.md` pass. Missing references, obstructed
subjects and unimplemented details stay pending. Do not approve unseen variants
or propagate approval across versions without evidence.

Private `.litematic` files, jars, original textures and images stay under ignored
`fixtures/private` or `renders` directories. Public automated image goldens must
use synthetic fixtures and original diagnostic textures.
