---
title: "Materials and Resource Packs"
description: "Load vanilla textures, apply a custom pack, and find missing models or textures."
---

`blockscope render model.litematic` renders the layout without external assets. Vanilla textures require a Minecraft Java Edition client jar matching the schematic's game version.

## Load vanilla textures

Replace `client.jar` with the client jar path. Blockscope reads the jar without extracting it into the working directory.

```sh
blockscope render model.litematic --client-jar client.jar --output vanilla.png
```

For extracted assets, locate `assets/minecraft/`. If the working directory contains `assets/minecraft/textures/`, use:

```sh
blockscope render model.litematic --assets ./assets --output vanilla.png
```

`--assets` also accepts the directory containing `assets/`.

## Apply a custom pack

Resource packs may replace only a subset of textures. Keep `--client-jar` to provide vanilla assets for files not included in the pack.

```sh
blockscope render model.litematic --client-jar client.jar --resource-pack ./packs/my-pack.zip --output custom.png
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

Source builds also list missing texture paths in `renderMaterials.missingPaths`. For missing items or text, check `renderReport` diagnostics. The complete lookup rules are documented in [resource-pack materials](/textures).

Client jars and resource packs must be supplied separately. The repository does not distribute Minecraft assets. Their use is subject to the Minecraft EULA and the pack's license.

[CLI reference](/user/cli) · [Limits and security](/user/limits) · [Troubleshooting](/user/troubleshooting) · [简体中文](/zh/user/materials)
