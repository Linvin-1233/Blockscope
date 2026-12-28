# Entity discovery and model configuration

`cargo xtask entity-sync` downloads the current official release and its Java
libraries from Mojang's launcher manifest, verifies every download's SHA-1 and
size, inspects the client JAR archive, and discovers the actual entity registry
and baked model layers in an isolated Java process. It writes model configuration
files and an entity catalog for review. It does not infer entities from texture
names or copy game code or images into the repository.

The tool requires Python 3 (standard library only) and a JDK matching the release.
Automatic downloads also require network access. The GitHub workflow resolves the
release's Java requirement before installing the JDK. Generation leaves source
catalog files unchanged and sets `reviewed: false` on every model and variant.

## Run locally

```powershell
cargo xtask entity-sync --version 26.2 --output out/entity-sync-26-2
```

Omit `--version` to use the latest stable release. Downloads are cached under
`cache/entity-sync`, verified again when reused, and excluded from git. Use
`--cache <directory>` to select a different local cache. An existing output
directory must be empty so previous review evidence is preserved.

To inspect an existing mapped client JAR and local libraries:

```powershell
cargo xtask entity-sync --jar fixtures/private/texture/26.2-Fabric.jar `
  --libraries cache/entity-sync/libraries-<client-sha1> `
  --version 26.2 --output out/entity-sync-local
```

`--jar` and `--libraries` must be supplied together. The library directory may
contain nested directories. `--python <executable>` selects the Python interpreter.
An explicitly requested version must match `version.json` inside the JAR.

The default `--profile named` requires readable client class names. For an
obfuscated historical client, supply a locally remapped JAR using official
mappings, or use a supported local extraction profile: `1.20.1`, `1.21.10` or
`1.21.11`. A historical profile must match the JAR's version and requires local
`--jar` and `--libraries` inputs. These profiles extract baked layers, not the
entity registry; `entityRegistryAvailable=false` means the empty ID list is not
registry coverage evidence.

`--offline` requires both local inputs and does not invoke the downloader.
`--validate-only <saved-output-directory>` validates saved candidates without
starting a JVM. A JAR/library ABI mismatch fails with retained diagnostics;
the tool does not guess missing classes or discard version checks.

## Generated files

| File | Meaning |
| --- | --- |
| `report.json` | Actual non-player registry IDs, new/removed IDs, new candidate IDs, version coverage, unsupported layers, ambiguous textures, required renderer review, input hashes |
| `models/*.json` | Individual normalized model-family configuration files from baked layers |
| `entities.json` | Catalog candidates where the exact `entity-id#main` layer and one texture path exist |
| `versions.json` | The exact inspected release and its data version |
| `inventory.json` | Raw registered baked layers, hierarchy, transforms, geometry and UV data |
| `texture-inventory.json` | Local entity/block PNG paths and dimensions |
| `extractor/` | Compiled helpers, raw extraction output and logs retained for local diagnosis |

The Rust command loads `versions.json`, `entities.json` and `models/*.json`
through `EntityCatalog::from_json` before reporting success. This validates the
runtime schema and model references, not renderer or visual correctness. Coordinates, hierarchy, rotations,
part/root scaling and box inflation are preserved under the Y-up conversion. A
per-axis cube deformation has no schema field, so the undeformed box moves into a
`__jar_cube_<part>_<index>` child part that is scaled about the box centre; the
vertices preserve the deformation while UV dimensions stay unscaled. The
converter also preserves per-cube `uvScale` and face selection. Zero texture
dimensions remain unsupported and are recorded in `report.json`. The validation
gate rejects any written `reviewed` flag other than `false`.

Main-layer association and a unique texture are only candidate evidence. Model
constructors/renderers can change scales, poses, visibility, overlay slots and
NBT selection. Special entities can use item, block, text, sprite or procedural
renderers. Source catalog changes therefore require explicit renderer/state integration and
visual inspection. The report records ambiguous texture sets without selecting
an arbitrary default. Generation preserves hand-authored registrations and their
version ranges.

`--require-complete` exits unsuccessfully after writing the report if new IDs,
unsupported layers, unresolved associations, required renderer reviews, unavailable
registry extraction or uncovered version ranges remain. Discovery does not grant
visual approval.

## CI

`.github/workflows/entity-sync.yml` runs synthetic discovery/conversion tests and
the repository quality gate for relevant pull requests and pushes to `main`.
Every day at 04:17 UTC, and on manual dispatch, it resolves the latest release,
downloads verified inputs, generates schema-checked model configurations and
uploads a 14-day `entity-config-candidates-<version>` artifact. JARs, libraries,
compiled helpers and textures are excluded from that artifact; a step fails the
job when the candidate directory contains anything other than JSON and Markdown.

The job summary lists new IDs and generated configuration counts. Source
integration uses `report.json` to identify model, selector and renderer changes;
fixed-camera visual evidence remains a separate requirement. Generated artifacts
do not overwrite source registrations. No job commits, approves or merges a model.

Verification commands:

```powershell
python -m unittest discover -s xtask/tools -p "test_entity_*.py"
cargo xtask entity-sync --version 26.2 --output out/entity-sync-check
cargo xtask check
```

## Historical local verification: 2026-12-07

The recorded run used a local unobfuscated 26.2 client JAR and cached libraries:

```powershell
cargo xtask entity-sync --jar fixtures/private/texture/26.2-Fabric.jar `
  --libraries cache/entity-sync/libraries-2dc72797acbc1b63fc16a11c4ac393605f453754 `
  --version 26.2 --output out/entity-sync-verify
```

The run recorded 157 non-player registry IDs, 358 baked layers, 355 generated
models, 10 entity candidates, 3 unsupported layers and 147 unresolved associations.
The source catalog covered all IDs in that inventory, so the report listed no new
ID. At that time, `minecraft:arrow#main` and `minecraft:player#cape` were unsupported
because of per-cube UV scaling; `minecraft:boat#water_patch` had a 0x0 material.
The converter now represents per-cube UV scaling, so these historical counts are
not a current completeness result.

A separate run against a catalog copy with five IDs removed reported exactly
those five IDs as new. Two had an exact main layer and a unique texture and became
new candidates. The run left the source registrations unchanged.

Workflow action references follow the official
[checkout](https://github.com/actions/checkout),
[setup-java](https://github.com/actions/setup-java), and
[upload-artifact](https://github.com/actions/upload-artifact) documentation.
The launcher metadata source is Mojang's
[version manifest](https://piston-meta.mojang.com/mc/game/version_manifest_v2.json).
