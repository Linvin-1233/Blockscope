# Automatic entity discovery and model configuration

`cargo xtask entity-sync` downloads the current official release and its Java
libraries from Mojang's launcher manifest, verifies every download's SHA-1 and
size, inspects the client JAR archive, and discovers the actual entity registry
and baked model layers in an isolated Java process. It writes model configuration
files and an entity catalog for review. It does not infer entities from texture
names or copy game code or images into the repository.

The tool requires Python 3 (standard library only), a JDK matching the release,
and network access for automatic downloads. The GitHub workflow resolves the
release's Java requirement before installing the JDK. Existing source catalog
files remain intact; each generated model and variant has `reviewed: false`.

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

Official older obfuscated clients require a locally remapped JAR using official
mappings. Automatic downloads fail with an explicit compatibility diagnostic for
these clients; they never guess class names or claim a successful empty inventory.

## Generated files

| File | Meaning |
| --- | --- |
| `report.json` | Actual non-player registry IDs, new/removed IDs, new candidate IDs, version coverage, unsupported layers, ambiguous textures, required renderer review, input hashes |
| `models/*.json` | Individual normalized model-family configuration files from baked layers |
| `entities.json` | Catalog candidates where the exact `entity-id#main` layer and one texture path exist |
| `versions.json` | The exact inspected release and its data version |

The Rust command loads all generated files through `EntityCatalog::from_json`
before reporting success. This checks that the generated configurations use the
real runtime schema and valid model references. Coordinates, hierarchy, rotations,
part/root scaling and box inflation are preserved under the Y-up conversion. A
per-axis cube deformation has no schema field, so the undeformed box moves into a
`__jar_cube_<part>_<index>` child part that is scaled about the box centre; the
vertices match vanilla and the UV dimensions stay unscaled. Per-cube UV scaling
and a zero texture size remain explicit gaps in `report.json`. The gate also fails
when any written `reviewed` flag is not `false`, so a candidate artifact can never
approve itself.

Main-layer association and a unique texture are only candidate evidence. Model
constructors/renderers can change scales, poses, visibility, overlay slots and
NBT selection. Special entities can use item, block, text, sprite or procedural
renderers. These need explicit integration and visual inspection before source
catalog registrations are updated. Ambiguous texture sets are recorded rather
than selecting an arbitrary default. Existing hand-authored registrations and
their version ranges are preserved.

`--require-complete` exits unsuccessfully after writing the report if new IDs,
unsupported layers, unresolved associations, renderer reviews or uncovered version
ranges remain. Successful discovery by itself never grants visual approval.

## CI

`.github/workflows/entity-sync.yml` runs synthetic discovery/conversion tests and
the repository quality gate for relevant pull requests and pushes to `main`.
Every day at 04:17 UTC, and on manual dispatch, it resolves the latest release,
downloads verified inputs, generates schema-checked model configurations and
uploads a 14-day `entity-config-candidates-<version>` artifact. JARs, libraries,
compiled helpers and textures are excluded from that artifact; a step fails the
job when the candidate directory contains anything other than JSON and Markdown.

The job summary lists new IDs and the generated configuration counts. Download
the artifact, inspect `report.json`, integrate the appropriate model/selector
changes, and produce the existing fixed-camera visual report before approval.
Generated candidates are review artifacts rather than silent source overwrites.
No job commits, approves or merges a generated model.

Verification commands:

```powershell
python -m unittest discover -s xtask/tools -p "test_entity_*.py"
cargo xtask entity-sync --version 26.2 --output out/entity-sync-check
cargo xtask check
```

## Local verification (2026-12-07)

Against the local unobfuscated 26.2 client JAR and its cached libraries:

```powershell
cargo xtask entity-sync --jar fixtures/private/texture/26.2-Fabric.jar `
  --libraries cache/entity-sync/libraries-2dc72797acbc1b63fc16a11c4ac393605f453754 `
  --version 26.2 --output out/entity-sync-verify
```

157 non-player registry IDs, 358 baked layers, 355 generated models, 10 entity
candidates, 3 unsupported layers and 147 unresolved associations. The source
catalog registers every current registry ID, so the report lists no new ID. The
three unsupported layers are real client data: `minecraft:arrow#main` and
`minecraft:player#cape` scale UVs per cube, and `minecraft:boat#water_patch` has a
0x0 material. Re-running against a catalog copy with five IDs removed reports
exactly those five IDs as new, promotes the two that have an exact main layer and
a unique texture to new candidates, and leaves every source registration intact.

Workflow action references follow the official
[checkout](https://github.com/actions/checkout),
[setup-java](https://github.com/actions/setup-java), and
[upload-artifact](https://github.com/actions/upload-artifact) documentation.
The launcher metadata source is Mojang's
[version manifest](https://piston-meta.mojang.com/mc/game/version_manifest_v2.json).
