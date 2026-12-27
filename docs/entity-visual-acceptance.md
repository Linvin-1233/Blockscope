# Entity visual acceptance

`cargo xtask entity-visual-report` turns the local private corpus into repeatable
CLI renders, a catalog/texture audit, and an HTML/JSON evidence report. It also
compares subsequent renders against an earlier candidate using decoded RGBA.
It does not approve visual correctness or change any `reviewed` flag.

Final visual acceptance belongs to the user, one entity/state/version at a time.
Automatic checks, candidate generation and preliminary image inspection never
grant that approval. Unreviewed cases remain pending even when every test passes.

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

Each sample writes `sample.litematic`, `audit.json`, `render.json`, `case.json`
and stderr logs. Default views are yaw 0, 90, 180, 225 and 270 (CPU exact, one
thread, flat lighting, transparent background, supersample 1); `--views` accepts
a separate set of at least two distinct integer angles. Painting variants
produce one sample per motive. `report.json` records `visualApproval:
"pending-user-review"`, a stable entity/state/version `caseId`, pending
`humanReview`, the data version, JAR and CLI binary SHA-256, witness NBT,
missing textures and render statistics. `index.html` links every view and audit;
`review-checklist.json` keeps the individual user decisions separate from rendering.

`--cases <json>` supplies explicit saved entity states or block entities instead
of synthesizing catalog predicates. The schema is `{"schemaVersion":1,"samples":[]}`;
each sample names `id`, `sample`, optional matching `dataVersion`, and `data`.
Block entities additionally use `"kind":"block-entity"` and an actual `blockState`
with `Name` and `Properties`. A wrong JAR/data version or duplicate case fails
before rendering. Typed NBT such as
`{"$nbt":"int-array","value":[305419896,-1698898192,0,1]}` preserves saved UUID
arrays instead of silently turning them into lists. Scalar byte/short/int/long/
float/double and byte/int/long arrays are supported.

Local `references` may link previous implementation images for side-by-side
inspection; network and script URLs are rejected. Such references are not original
client screenshots and never grant approval. A supplied witness also cannot grant
itself approval: every new run starts with `humanReview.status=pending-user-review`.
Existing output directories are never reused.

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

Cube mirroring reflects X vertex positions and reverses polygon winding while
retaining vertex UVs. This exchanges the west/east atlas faces; merely flipping
U on each same-facing polygon is not equivalent. Independent asymmetric-box
fixtures cover all six faces, both inflate signs and finite zero-thickness
planes, with a baked dragon-head horn checking scaled and rotated placement.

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

Record the reference, review result and covered version/state/variant scope. Only
set `reviewed=true` after the required geometry/UV/static-pose checks and the
user's explicit final approval of that individual item. Automatic checks,
preliminary inspection and sampling do not approve any unreviewed item. Missing
references, obstructed subjects and unimplemented details stay pending. Do not
approve unseen variants or propagate approval across versions.

## Initial local review batch — 2026-12-27 (r2, retained)

Open [the retained r2 review index](../renders/entity-review-batch-2026-12-26-r1/index-r2.html)
and [version/state checklist](../renders/entity-review-batch-2026-12-26-r1/review-checklist-all-versions-r2.json).
The checklist selects the latest available evidence per key and retains links to
superseded material. Earlier outputs are neither removed nor silently approved.

| Evidence status | Count |
| --- | ---: |
| Retained rendering groups, including earlier builds | 723 |
| PNG views at camera yaw 0/90/180/225/270 | 3615 |
| Latest rendered, unapproved checklist rows, including diagnostics | 704 |
| Planned rows without images in this batch | 5976 |
| Superseded case histories retained | 19 |
| User-approved rows in this batch | 0 |

Local JARs cover 1.20.1, 1.21.10, 1.21.11 and 26.2. The `flying-hands`
supplemental batches contain the current Allay/Vex, chest/minecart and standing,
wall and hanging-sign candidates. Each includes saved input, audit, renderer
report, stderr and multi-angle images; new pages show camera labels and diagnostics.
The 26.2 special-item closeups use an explicit saved display scale of 4, not
fabricated model geometry. Real item definitions may select ordinary icon models;
these samples do not prove every registered special handler was exercised.

Automatic evidence only:

- [Final scoped check log](../renders/entity-review-batch-2026-12-26-r1/final-source-checks.log):
  167 targeted Rust regressions, 26 extraction and 8 gallery tests pass;
  native and WASM Clippy pass. This is not a full workspace/private-corpus run.
- [Artifact precheck](../renders/entity-review-batch-2026-12-26-r1/artifact-precheck-r2.json):
  all generated views have readable PNG containers and valid local links.
  Alpha-only sampling covers 28 nonempty frames with no frame-edge pixels;
  other pixels are not decoded by this check.
- Actual desktop/mobile layouts at 1000/320 px show no horizontal overflow or
  browser errors. Retained
  [desktop](../renders/entity-review-batch-2026-12-26-r1/browser-review-desktop-r2.png)
  and [mobile](../renders/entity-review-batch-2026-12-26-r1/browser-review-mobile-r2.png)
  screenshots are usability evidence, not model approval.

No independent original-client screenshots were supplied. Profile fallback,
missing-context, missing-texture and empty-payload diagnostics remain unapproved.
Six 1.21.10 animal cases still lack textures; full historical model extraction is
blocked by matching local library ABIs. The other 20 declared versions lack
matching local JAR evidence. Historical poses, potion-arrow selection, projected
portal effects, original multi-item scatter/seed fidelity, billboard calibration
and required transient/world context remain open in `tasks/todo.md`.
Absent images do not themselves prove missing implementation; successful render
commands do not prove correct geometry, UV, pose or original-client equivalence.

## Retained native-layer visibility supplement — r3

Use [the retained r3 index](../renders/entity-review-batch-2026-12-26-r1/index-r3.html)
and [r3 checklist](../renders/entity-review-batch-2026-12-26-r1/review-checklist-all-versions-r3.json).
The r2 entry and all earlier materials remain intact.

| Evidence status | Count |
| --- | ---: |
| Retained rendering groups | 779 |
| Multi-angle PNG files | 3895 |
| Latest rendered, unapproved rows, including diagnostic-only cases | 751 |
| Planned rows still without images | 5973 |
| Superseded case histories retained | 28 |
| User-approved rows | 0 |

Bytecode fingerprint discovery and retained javap cover all four local JARs.
The supplement restores historical mushroom attachments, suppresses the ordinary
invisible mushroom/pumpkin layers, and preserves the native true Pumpkin default
when its saved field is missing. `Glowing` explicitly reports missing outline
pass/viewer/team context; opaque geometry is never evidence that an outline was
implemented.

[Latest targeted checks](../renders/entity-review-batch-2026-12-26-r1/native-layer-visibility-final-checks.log)
contain 143 passing Rust tests and passing native/WASM Clippy.
[Updated artifact checks](../renders/entity-review-batch-2026-12-26-r1/artifact-precheck-r3.json)
cover all view files and local links plus 84 alpha-only samples, including 24
expected transparent invisible cases. Transparent output must be reviewed against
the declared state and diagnostics; it is not automatically a failure or approval.
The actual warning UI is retained in
[this screenshot](../renders/entity-review-batch-2026-12-26-r1/browser-outline-warning-r3.png).
Final visual approval belongs solely to the user. Remaining implementation and
version-evidence gaps still require code or source evidence; this handoff does
not mark them complete or transfer implementation work to the reviewer.

## Current saved-arrow texture supplement — r4

Use [the latest index](../renders/entity-review-batch-2026-12-26-r1/index-r4.html)
and [latest checklist](../renders/entity-review-batch-2026-12-26-r1/review-checklist-all-versions-r4.json).
Earlier materials remain intact.

| Evidence status | Count |
| --- | ---: |
| Retained rendering groups | 812 |
| Multi-angle PNG files | 4060 |
| Latest rendered, unapproved rows, including diagnostic-only cases | 783 |
| Planned rows still without images | 5971 |
| Superseded case histories retained | 29 |
| User-approved rows | 0 |

All four local renderers use signed color > 0. The supplement distinguishes
legacy root Color/Potion/custom effects from modern pickup-item components,
including zero/negative colors, obsolete roots, empty stacks and legacy
empty-versus-hidden effects. Modern derived ARGB colors are negative; no body
tint is invented to make a named potion look colored.

[The final check log](../renders/entity-review-batch-2026-12-26-r1/arrow-state-final-checks-r3.log)
contains 112 passing Rust tests and passing native/WASM Clippy.
[Artifact checks](../renders/entity-review-batch-2026-12-26-r1/artifact-precheck-r4.json)
cover all local links/PNG containers and 117 selected alpha-only samples.
[The actual review UI](../renders/entity-review-batch-2026-12-26-r1/browser-arrow-states-r4.png)
shows angle labels, pending-user status and declared limitations.

Texture selection does not complete projectile support: 1.20.1 still uses a
generic billboard, 1.21.10 retains that version fallback, and 1.21.11 still borrows
unapproved 26.2 geometry. Heading, pitch and saved shake remain unimplemented.
None of these candidates has received the user's final visual approval.

Private `.litematic` files, jars, original textures and images stay under ignored
`fixtures/private` or `renders` directories. Public automated image goldens must
use synthetic fixtures and original diagnostic textures.
