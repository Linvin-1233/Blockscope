---
title: "Materials and Resource Packs"
description: "Load vanilla textures, apply a custom pack, and find missing models or textures."
---

`blockscope model.litematic` checks common Windows, macOS and Linux locations for the official launcher, Prism Launcher, MultiMC, Modrinth App and CurseForge. It never downloads files. It prefers vanilla clients and matches `world_version` in `version.json` to the schematic data version. The nearest version wins if there is no exact match, with ties going to the older version. Mismatch warnings show both game versions, falling back to a numeric data version only for unknown releases. If none is available, you get a warning and built-in colors.

Pass a file or directory with `--jar` (also `--client-jar`) to override discovery. `--assets` also disables discovery. `--resource-pack` overlays the base assets. Services and other subcommands still require explicit assets.

## Load vanilla textures

Replace `client.jar` with the client jar path. Blockscope reads the jar without extracting it into the working directory.

```sh
blockscope model.litematic --client-jar client.jar --output vanilla.png
```

For extracted assets, locate `assets/minecraft/`. If the working directory contains `assets/minecraft/textures/`, use:

```sh
blockscope model.litematic --assets ./assets --output vanilla.png
```

`--assets` also accepts the directory containing `assets/`.

## Apply a custom pack

Resource packs may replace only a subset of textures. Keep `--client-jar` to provide vanilla assets for files not included in the pack.

```sh
blockscope model.litematic --client-jar client.jar --resource-pack ./packs/my-pack.zip --output custom.png
```

`--resource-pack` accepts a directory, ZIP, or jar. Matching blockstate definitions, models, and textures in the pack take precedence. The default `nearest` filter preserves pixel edges; `--texture-filter linear` interpolates samples for high-resolution packs.

## Diagnose missing models and textures

Compare `vanilla.png` and `custom.png` to isolate resource-pack overrides. If only the custom render is incorrect, check the files overridden by the pack. Generate a `materials` report with the same asset arguments as the render:

```sh
blockscope materials model.litematic --client-jar client.jar --resource-pack ./packs/my-pack.zip --json
```

The `entries` fields distinguish model source from texture status:

- `pack-model` means the renderer found a pack model. `chest` uses the built-in body, lid, and latch.
- `fallback` means the renderer used built-in geometry, not necessarily that textures are missing. A model with no elements can supply a `particle` texture for that geometry. `textured` indicates whether a texture is present.
- `unknown` marks unrecognized blocks, shown in magenta.

`renderMaterials.missingPaths` also lists missing texture paths. For missing items or text, check `renderReport` diagnostics. The complete lookup rules are documented in [resource-pack materials](/textures).

Client jars and resource packs must be supplied separately. The repository does not distribute Minecraft assets. Their use is subject to the Minecraft EULA and the pack's license.

[CLI reference](/user/cli) · [Limits and security](/user/limits) · [Troubleshooting](/user/troubleshooting) · [简体中文](/zh/user/materials)
