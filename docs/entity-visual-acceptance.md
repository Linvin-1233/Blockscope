# Entity visual acceptance

`cargo xtask entity-visual-report` renders a local private corpus through the CLI,
audits catalog and texture selection, and writes HTML/JSON evidence. It compares
candidate runs using decoded RGBA pixels without changing `reviewed` flags.

The user grants final visual acceptance for each entity, state and version.
Automated checks establish reproducibility and detect regressions; they do not
establish original-client equivalence. The historical results below retain
their original validation scope.

Paths under `fixtures/private` and `renders` refer to ignored local inputs and
artifacts, not files distributed with the public documentation. Artifact paths
are recorded as code text for use in the originating workspace.

## Private corpus rendering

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

The manifest pins expected versions and counts. An intentional fixture change
requires a corresponding manifest update after its version and counts have been
verified. Missing inputs, empty or duplicate inventories, unsafe file names and
count mismatches fail. The command forces parser/mesh limits because the item
stress fixture exceeds ordinary limits; memory use can therefore exceed the
default limits.

## Isolated catalog witnesses

`cargo xtask entity-gallery` renders a synthetic entity for each catalog variant
through the CLI. Isolated inputs remove occlusion from surrounding structures:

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

Local `references` can identify previous implementation images for side-by-side
inspection; network and script URLs are rejected. These images are not independent
original-client references. Each new run starts with
`humanReview.status=pending-user-review` and requires an empty output directory.

An unwitnessable variant predicate produces an error sample rather than a render
of the default variant. Any failed sample causes a nonzero exit code. The gallery
does not change `reviewed` flags.

### Recorded data-version-4903 gallery

A whole-catalog run produced 377 samples: 372 rendered and 5 recorded as errors.
The errors were variants containing a negated predicate: `minecraft:bee`
`angry`, `angry_baby`, `angry_nectar`, `angry_nectar_baby` and
`minecraft:tropical_fish` `kob_packed`. The witness builder did not synthesize
values for negation; these variants required explicit witnesses. Successful
samples retained `audit.json`, `render.json` and three views each.

## Evidence and comparisons

The corpus report's `index.html` lists five views per case: yaw 0, 90, 180, 270
and 45 degrees, at elevation 20 degrees. Rendering uses CPU exact projection,
one thread, flat lighting, transparent background and supersample 1. The camera
fits each scene independently. The report includes:

- `inspect.json`: actual input version, counts, bounds, and parser diagnostics.
- `audit.json`: observed IDs/variants, unknown IDs, version/variant fallbacks,
  selector gaps, missing entity textures, and unconsumed NBT keys.
- `render.json`: actual CLI render statistics for every view.
- `*-command.json` and `*.stderr.txt`: replay arguments and diagnostics.
- `report.json`: case/input/jar hashes, render settings, CLI binary hash/version,
  audit-tool hash, image pixel hashes, and comparison results.

A baseline comparison uses a separate output directory:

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

An identical repeat establishes determinism for those inputs and settings, not
model, pose or texture correctness. Neither this command nor `golden-update`
updates the baseline.

## Historical corpus results: 2026-12-07

Both runs of the five supplied fixtures completed: 25 views per run, 196276 entity
instances and 16 block entities. All 25 decoded RGBA images matched exactly.
The observed 12 entity IDs are armor stand, boat, creeper, fox, goat, item, llama,
magma cube, minecart, pillager, snow golem and zombified piglin. There were no
unknown IDs, version/variant fallbacks, uncovered selectors or missing entity
textures. This audit does not establish complete item/block texture coverage.
The separate CLI dropped-item suite also passed all three tests, including the
private stress fixture and its texture-color checks.

Image inspection and NBT audit recorded the following coverage limits:

- The general 120-entity fixture contains overlapping entities and glass. Scene
  views cannot prove visibility or correctness of every individual entity.
- The three magma-cube sizes appeared distinct. The run did not include an
  original-client comparison of proportions or UV direction.
- Despite its name, the shulker-farm fixture contains no shulker entity. Its six
  entities are one armor stand, two boats, two minecarts and one snow golem, many
  hidden by the structure. It cannot provide shulker visual acceptance.
- The initial sign output used a generic vertical plank and omitted text. This
  was a visual failure despite the successful catalog audit and deterministic
  repeat. Zero ordinary entities in this fixture is expected.
- The audit listed saved fox poses, goat horns, hand/armor items, armor-stand
  invisibility and other unconsumed fields. It did not classify every field as
  a visual gap or simulation/metadata. Counts of unconsumed `(entity ID, key)`
  pairs were 65, 0, 12, 1, 11, respectively in the table order above.

## Historical pillager and UV correction: 2026-12-07

The general fixture's eight pillagers carried crossbows. The earlier illager
model selected crossed arms, whose atlas region was fully transparent in the
pillager texture, and omitted independent arms. The correction selected neutral
independent arms when empty-handed and static crossbow-hold angles when either
saved hand contained a nonempty crossbow. It read both `HandItems` and
`equipment.mainhand/offhand`, with arm pitch following head pitch. The run did
not infer charging, attack or celebration animation; held item geometry remained
outside that correction's coverage.

The corrected illager geometry retained unscaled model pixels for UV unfolding;
the variant applied the renderer's 0.9375 scale. Default poses hid the hat and
independent arms, the illusioner enabled its hat, and pillager state enabled
independent arms. Other illagers retained crossed-arm rest poses. This record
did not validate villager/witch family geometry.

The same inspection identified a shared cap-UV error: raw Y-down `Cube.DOWN`
became the normalized top face without exchanging atlas caps. The correction
used original polygon-to-vertex mapping, including mirrored and inflated boxes,
and changed cap pixels in other families. Mapping tests used an independent
vertex oracle rather than rectangle bounds.

Cube mirroring reflects X vertex positions and reverses polygon winding while
retaining vertex UVs. This exchanges west/east atlas faces; flipping U separately
on each same-facing polygon is not equivalent. Asymmetric-box fixtures covered
all six faces, both inflate signs and finite zero-thickness planes; a baked
dragon-head horn covered scaled and rotated placement.

The recorded regressions covered old/new equipment, either hand,
empty/non-crossbow stacks, head pitch, crossed/independent arm vertices and UVs,
default hat visibility and fixed hidden-part name validation. Original-client
references were absent, and no `reviewed` flags changed. Consuming an equipment
NBT key for pose selection did not prove complete equipment rendering.

The local candidate report was
`renders/entity-visual-pillager-fix-2026-12-07/index.html`, with isolated views in
`renders/arm-review/index.html`. All 25 views rendered and passed catalog/texture
audit. Comparison against the sign-fix candidate reported changes in 11 views:
all five general-entity views, all five magma-cube cap views and eight pixels
in one farm view. Signs and dropped-item stress were unchanged. The regression
command exited nonzero and retained the previous candidate.
The recorded workspace test result was 957 passed and 13 ignored; the explicit
26.2 real-JAR humanoid test and workspace Clippy also passed. At that time, the
full gate stopped at supervise/view-validation formatting. These were automated
validation results, not visual acceptance.

## Historical regular-sign correction

The regular-sign correction replaced the plank with positioned boards and
standing posts, used the legacy 64x32 atlas, and read front/back or legacy
`Text1`–`Text4` NBT. It included dyed text, glowing outlines and first-line clipping
at 90 font pixels. The corrected path retained block-entity NBT by default;
`--ignore-block-entity-nbt` disabled those details and reduced parsing memory for
container-heavy files. CLI streaming was disabled for sign text, and explicit
service stream requests were rejected. Hanging signs were outside this record.

The private sample also rendered at yaw 225 to expose all four fronts; the local
artifact was `renders/sign-fixed-225.png`. The earlier baselines retained evidence
of the incorrect output. Recorded regressions covered geometry, atlas UV,
modern/legacy front/back text, explicit NBT skip, line clipping and
ordinary/streaming service behavior.

## User acceptance procedure

For each declared version/family/variant, capture an independent original-client
reference with matching NBT, resource version, orientation and controlled pose.
Compare geometry, proportions, UV direction, texture/overlay selection, static
pose, transparency and attachments. Use isolated entity views when the source
structure obscures the subject. Compare shapes and texture landmarks across
renderers; differing lighting/projection makes whole-image exact comparison
unsuitable for original-client screenshots.

Record the reference, review decision and covered version/state/variant scope.
Set `reviewed=true` only after geometry/UV/static-pose checks and the user's
explicit approval of that individual item. Missing references, obstructed
subjects and unimplemented details remain pending. Approval does not extend to
unseen variants or other versions.

## Historical review batch: 2026-12-27, r2

The local r2 index was
`renders/entity-review-batch-2026-12-26-r1/index-r2.html`; the version/state
checklist was
`renders/entity-review-batch-2026-12-26-r1/review-checklist-all-versions-r2.json`.
The checklist selected the latest available evidence per key and retained
superseded material without granting approval.

| Evidence status | Count |
| --- | ---: |
| Retained rendering groups, including earlier builds | 723 |
| PNG views at camera yaw 0/90/180/225/270 | 3615 |
| Latest rendered, unapproved checklist rows, including diagnostics | 704 |
| Planned rows without images in this batch | 5976 |
| Superseded case histories retained | 19 |
| User-approved rows in this batch | 0 |

Local JAR evidence covered 1.20.1, 1.21.10, 1.21.11 and 26.2. The `flying-hands`
batches contained Allay/Vex, chest/minecart and standing, wall and hanging-sign
candidates, with saved inputs, audits, renderer reports, stderr and multi-angle
images. The pages included camera labels and diagnostics. The 26.2 special-item
closeups used an explicit saved display scale of 4. Because real item definitions
can select ordinary icon models, these samples did not establish execution of
every registered special handler.

Recorded automated evidence:

- `renders/entity-review-batch-2026-12-26-r1/final-source-checks.log` recorded
  167 passing targeted Rust regressions, 26 extraction tests, 8 gallery tests,
  and passing native/WASM Clippy. It was not a full workspace/private-corpus run.
- `renders/entity-review-batch-2026-12-26-r1/artifact-precheck-r2.json` recorded
  readable PNG containers and valid local links for all generated views.
  Alpha-only sampling covered 28 nonempty frames with no frame-edge pixels;
  the check did not decode other pixels.
- Desktop/mobile layouts at 1000/320 px showed no horizontal overflow or browser
  errors. Local screenshots were
  `renders/entity-review-batch-2026-12-26-r1/browser-review-desktop-r2.png` and
  `renders/entity-review-batch-2026-12-26-r1/browser-review-mobile-r2.png`.
  These documented report usability, not model correctness.

The batch contained no independent original-client screenshots. Profile fallback,
missing-context, missing-texture and empty-payload cases remained unapproved.
Six 1.21.10 animal cases lacked textures; matching local library ABIs blocked
complete historical model extraction. The other 20 declared versions lacked
matching local JAR evidence. The contemporaneous gap inventory in `tasks/todo.md`
listed historical poses, potion-arrow selection, projected portal effects,
original multi-item scatter/seed fidelity, billboard calibration and required
transient/world context. These are historical scope limits, not conclusions about
all later implementations. Missing images alone do not prove missing code, and
render completion does not prove original-client equivalence.

## Historical native-layer visibility evidence: r3

The local index was `renders/entity-review-batch-2026-12-26-r1/index-r3.html`;
the checklist was
`renders/entity-review-batch-2026-12-26-r1/review-checklist-all-versions-r3.json`.
The r3 artifacts retained r2 and earlier case histories.

| Evidence status | Count |
| --- | ---: |
| Retained rendering groups | 779 |
| Multi-angle PNG files | 3895 |
| Latest rendered, unapproved rows, including diagnostic-only cases | 751 |
| Planned rows still without images | 5973 |
| Superseded case histories retained | 28 |
| User-approved rows | 0 |

Bytecode fingerprint discovery and retained javap output covered all four local
JARs. This batch included historical mushroom attachments, suppression of ordinary
invisible mushroom/pumpkin layers, and the native `Pumpkin=true` default when the
saved field was absent. `Glowing` reported missing outline-pass/viewer/team context;
opaque geometry did not establish an implemented outline pass.

The local log
`renders/entity-review-batch-2026-12-26-r1/native-layer-visibility-final-checks.log`
recorded 143 passing Rust tests and passing native/WASM Clippy.
`renders/entity-review-batch-2026-12-26-r1/artifact-precheck-r3.json` covered
all view files and local links plus 84 alpha-only samples, including 24 expected
transparent invisible cases. Transparency required interpretation against the
declared state and diagnostics, rather than automatic failure or approval.
The warning UI screenshot was
`renders/entity-review-batch-2026-12-26-r1/browser-outline-warning-r3.png`.
Implementation and version-evidence gaps remained separate from user visual
acceptance.

## Historical saved-arrow texture evidence: r4

The local index was `renders/entity-review-batch-2026-12-26-r1/index-r4.html`;
the checklist was
`renders/entity-review-batch-2026-12-26-r1/review-checklist-all-versions-r4.json`.
Earlier case histories were retained.

| Evidence status | Count |
| --- | ---: |
| Retained rendering groups | 812 |
| Multi-angle PNG files | 4060 |
| Latest rendered, unapproved rows, including diagnostic-only cases | 783 |
| Planned rows still without images | 5971 |
| Superseded case histories retained | 29 |
| User-approved rows | 0 |

The four inspected local renderers tested signed color `> 0`. The batch
distinguished legacy root `Color`/`Potion`/custom effects from modern pickup-item
components, including zero/negative colors, obsolete roots, empty stacks and
legacy empty-versus-hidden effects. Modern derived ARGB colors were negative;
the implementation selected the native atlas without adding an arrow-body tint.

The local log
`renders/entity-review-batch-2026-12-26-r1/arrow-state-final-checks-r3.log`
recorded 112 passing Rust tests and passing native/WASM Clippy.
`renders/entity-review-batch-2026-12-26-r1/artifact-precheck-r4.json` covered
all local links/PNG containers and 117 selected alpha-only samples.
`renders/entity-review-batch-2026-12-26-r1/browser-arrow-states-r4.png` documented
angle labels, pending-user status and declared limitations.

At this revision, 1.20.1 used a generic billboard, 1.21.10 retained that version
fallback, and 1.21.11 used unapproved 26.2 geometry. Heading, pitch and saved shake
were unimplemented. Texture selection therefore did not establish complete
projectile support. None of the candidates had the user's final visual approval.

Private `.litematic` files, jars, original textures and images stay under ignored
`fixtures/private` or `renders` directories. Public automated image goldens must
use synthetic fixtures and original diagnostic textures.
