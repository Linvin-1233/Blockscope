---
title: "Resource-Pack Materials"
description: "Asset precedence, model and texture resolution, block coverage, supplemental resources, font support, and allocation limits."
---

Material preparation resolves block models, entity and item geometry, textures, and glyphs into a shared texture set. Block coverage and prepared-mesh texture counts have different scopes: **block coverage excludes entities and sign text**.

For example, a region containing only air and a dropped apple stack has `totalBlocks = 0` and `textured = 0` in `materials --json`, while its PNG can contain textured apples.

The fields and resolution rules below describe the current source tree. Asset flags and examples are in [Materials and Resource Packs](/user/materials).

## Report fields and counting scope

Comparisons between `materials` and `blockscope FILE` require the same input, resources, and content flags. `materials` requires at least one asset source and prepares the mesh without rasterizing it, so `renderReport.backendUsed` is `none`.

| Field in `materials --json` | What it measures |
| --- | --- |
| `entries[]` | One row per non-air block state. `state` includes properties, `count` is the number of occurrences, `kind` identifies the geometry source, `known` indicates recognition, and `textured` means at least one face has a texture. |
| Top-level `totalBlocks`, `textured`, `missingTextures` | `totalBlocks = packModels + chests + fallback + unknown`. `textured` sums `count` for rows with `textured = true`. `missingTextures` counts missing texture paths recorded while resolving these blocks, not block occurrences. |
| `renderMaterials` | `texturedQuads` and `untexturedQuads` count faces in the prepared mesh, including enabled supplemental geometry. `textures` and `textureBytes` give the size of the merged texture set in entries and bytes. `missingTextures` and `missingPaths` describe misses recorded in that set. |
| `renderReport.resources` | Check `materials`, `entities`, `items`, and `text` separately for preparation diagnostics. `missingTexturePaths` can also include font textures checked only for signs hidden by overlapping regions. |
| `renderReport.diagnostics[]` | Locate the record by `region`, `entityIndex`, `entityId`, and `variantId`, then read `code` and `message`. `renderReport.content` identifies the enabled content. |

Compute `textured / totalBlocks` only when the denominator is nonzero. Even if only the top face has a texture, every block in that row contributes to `textured`. Conversely, a solid-color face may need no texture. Mesh counts do not measure how many faces the camera can see.

## Block-model and texture resolution

### Asset lookup precedence

For each path, the CLI searches `--resource-pack`, `--client-jar`, then `--assets`, skipping absent sources. An overlay can replace a PNG while keeping the base model. If the overlay supplies a JSON file, it replaces the entire file. The loader neither merges the two documents nor retries the base file if the overlay contains invalid JSON.

A directory can start at the pack root, `assets/`, or `assets/minecraft/`. The loader reads jar and ZIP entries directly under `assets/minecraft/…` or `minecraft/…`. Blockstate and model files resolve under `assets/minecraft/`. A texture reference can name another namespace: `demo:block/oak` points to `assets/demo/textures/block/oak.png`. This does not enable modded block definitions under `assets/demo/blockstates/`.

### Model selection and face generation

1. In `blockstates/<name>.json`, a nonempty `variants` map takes precedence. A key need only match a subset of state properties. The key matching the most properties wins; `""` matches every state. Otherwise, `multipart` combines all unconditional parts and those whose `when` matches, including `AND`, `OR`, and `a|b` alternatives. Variant and `apply` arrays use the first entry, ignoring weights.
2. Follow `parent` in `models/<path>.json`. Child `textures` replace entries by name. Omitting `elements` inherits the parent's elements; an explicit `[]` clears them. A cycle or a recursion stack of 64 models stops further expansion. The child can still supply its own elements.
3. `from` and `to` define a cuboid. Element `rotation` and `rescale` precede the block state's X and Y rotations, in that order, around `(8, 8, 8)`. Faces can specify `uv`, `rotation`, `cullface`, and `tintindex`. Element rotation clears `cullface`. `uvlock` handles quarter turns. `shade` controls element shading and `ambientocclusion` controls vertex AO for the model.
4. Resolve each face's `texture` as a path, a variable such as `#side`, or an object containing `sprite`. **An undefined variable or a reference depth over 32 drops the face before there is a PNG path to report.** If the path resolves but the PNG is missing or undecodable, the face remains and uses a solid color. A `missingPaths` entry of `block/oak_planks` refers to `assets/minecraft/textures/block/oak_planks.png`.

A pack model qualifies as a full cube only with one selected variant, one unrotated element spanning exactly `0..16`, all six face directions declared, and state rotations in multiples of 90°. This flag describes geometry, not pixel opacity.

### Geometry fallback

| `kind` | Geometry source and diagnostic scope |
| --- | --- |
| `pack-model` | The pack produced at least one model face. Missing textures on individual faces do not replace the entire model. Bells, enchanting tables, and lecterns can also append built-in parts. |
| `chest` | Built-in closed body, lid, and latch. `facing` controls orientation and `type` selects a single chest or a half, such as `entity/chest/normal_left`. Trapped, copper, and single ender chests are supported. Missing textures preserve the shape. Double-chest seams and latch positions are approximate. |
| `fallback` | Built-in geometry can still have textures. Older signs can use `entity/signs/<wood>` or `entity/signs/hanging/<wood>`. The general fallback selects the model's `particle` first. Only if that reference doesn't resolve does it choose by block name and face, such as `block/oak_planks` for oak stairs. A missing PNG at the selected path leaves the built-in color. |
| `unknown` | Neither pack resolution nor the built-in style identifies the block. Without a usable texture it appears magenta. |

End portals and gateways use dedicated surfaces rather than ordinary model selection. In `renderReport.resources.materials`, `missingBlockstates` records absent state files, while `missingModels` includes unmatched variants and missing models. Neither counter captures all invalid JSON or equals the top-level `fallback` block count.

## Supplemental geometry and resources

Scene preparation also collects block states referenced by entities, item stacks, and fonts. The loaders produce read-only snapshots, then merge texture sets in block, entity, item, and text order. Block texture IDs stay unchanged. Other faces add the starting offset of their set. Merging deduplicates missing paths, so don't add the per-module counts. Item preparation also reads candidate branches: a missing texture need not appear in the current view.

### Entities and block entities

Entities use their region's nonzero `DataVersion`, otherwise the scene's `MinecraftDataVersion`. The built-in catalog uses the version, entity ID, and saved NBT to select a variant, texture slots, and path aliases. Part UVs use the model's `textureSize` or per-slot dimensions. Keep the same layout when replacing an image with a higher-resolution one.

- An unselected optional slot skips the corresponding part without reporting a missing texture. A required part texture missing on a known entity leaves gray faces (`#9E9E9E`); look for `ENTITY_MESH_MISSING_TEXTURE`. Unknown entities use a magenta fallback model and report `ENTITY_MESH_UNKNOWN_ENTITY`.
- Static block-entity shapes and saved details are separate. Check `ENTITY_MESH_BLOCK_ENTITY_MISMATCH` if the record doesn't fit the block at its position. `--no-entities` disables ordinary entities but leaves sign text enabled. `--no-block-entity-details` disables those details. Requesting details after skipping their input with `--ignore-block-entity-nbt` produces `BLOCK_ENTITY_NBT_IGNORED`.

### Item stacks and models

Stacks can use legacy `Count` / `tag` or modern `count` / `components`. **The data version selects the model entry point, not the capitalization of the stack fields.**

| Data version | Entry point under `assets/minecraft/` |
| --- | --- |
| Below `4189` | `models/item/<id>.json`. The last entry in `overrides` whose predicates all match wins. |
| From `4189` (1.21.4) | `items/<id>.json`. Use the `minecraft:item_model` component if present, otherwise the item ID. Supported nodes include `model`, `composite`, `select`, `range_dispatch`, `condition`, `special`, and `empty`. Definitions outside `minecraft` count toward `unsupportedNamespaces`. |

`builtin/generated` builds thin layers and side faces from the alpha contours of `layer0` through `layer4`. A missing PNG for a referenced layer can leave a gray slab. A dropped item with no model is skipped instead: check `renderReport.resources.items.missingModels` and `ENTITY_MESH_MISSING_ITEM`. Special items also require geometry support for that version. Check `specialModelIssues` and `ENTITY_MESH_MISSING_SPECIAL`. For example, support for an End portal block does not extend to the `end_cube` special item.

### Signs and text displays

Sign text comes from saved NBT, independently of the board model. Each side uses up to four lines from `front_text.messages` or `back_text.messages`; legacy signs use `Text1` through `Text4` on the front. Regular signs allow 90 font pixels per line and hanging signs allow 60. Only the first wrapped fragment of each saved line appears, so line clipping does not necessarily indicate a missing glyph.

Signs and `text_display` share `assets/minecraft/font/default.json`. If the default font cannot load, no text snapshot is available. Look for `ENTITY_MESH_MISSING_TEXT`. Font providers are searched in declaration order. Supported providers are `reference`, `space`, `bitmap`, and `unihex`. The loader skips `ttf` and `legacy_unicode` and increments `renderReport.resources.text.unsupportedProviders`. Check `fontErrors` and `missingTextures` as well.

An unavailable font can fall back to the default font. If the selected font lacks a glyph, layout tries the default font's `?`, then a translucent rectangle. Obfuscated text also uses a fixed `?`. `resources.text` describes font preparation, not the sum of per-line layout failures. Check individual diagnostics even when `missingGlyphs` is zero.

## Texture sampling, tint, and alpha

- **Frames and sampling.** Only a `.png.mcmeta` file with an `animation` key limits sampling to the top `min(width, height)` rows. Otherwise the full image is used. There is no animation playback. Ordinary UVs repeat outside `[0, 1)`. The default `nearest` uses nearest-neighbor sampling; `--texture-filter linear` enables bilinear interpolation. There are no mipmaps or general-purpose PBR, normal, or emissive maps.
- **Tint.** Ordinary block faces without `tintindex` receive no tint. With an index, the block determines the tint. Grass `#91BD59` and water `#3F76E4` are fixed; biome colormaps are not read. Redstone interpolates each channel from `#380000` to `#FF2020` using `t = sqrt(power / 15)`, then rounds. Power ranges from 0 to 15. The built-in palette uses the same curve to distinguish low signal levels.
- **Foliage.** Indexed oak, jungle, acacia, dark oak and mangrove leaves and vines use the fixed plains tint `#77AB2F`. Birch uses `#80A755` and spruce `#619961`. Cherry, azalea, flowering azalea, pale oak and orange, red and yellow poplar leaves keep their texture colors even when the model inherits `tintindex`. Legacy leaf items use the same rules at index 0.
- **Alpha.** Ordinary blocks start with the built-in style's layer. On an opaque block, a face without an explicit layer becomes cutout if any texel has alpha below 255. The CPU rasterizer multiplies texel and face colors channel by channel, then discards cutout samples with resulting alpha below 0.5. `force_translucent` instead requests translucent blending for that face.

Each asset is limited to 8 MiB uncompressed and each PNG dimension to 2048 pixels. A texture set is capped at 256 MiB. Scene preparation also defaults to 256 MiB across all modules, including generated textures. PNG allocation uses the original `width × height × 4` bytes. A 16 × 32 animation strip costs 2048 bytes even when only the top half is sampled. Merged sets hold at most 65,535 entries; `u16::MAX` means no texture. For `ASSET_LIMIT`, check source dimensions and total allocations first. `--force-limits` does not raise texture limits.

## Validation examples and output constraints

The [dropped-item integration tests](https://github.com/Linvin-1233/Blockscope/blob/main/crates/cli/tests/dropped_items.rs) construct the air-and-apple scene with synthetic assets. The stack at data version `3953` uses `components`, but its model still comes from `models/item/apple.json`. The focused command, run from the repository root, is:

```sh
cargo test -p blockscope-cli --test dropped_items materials_
```

With entities enabled, this scene should have positive `renderMaterials.texturedQuads`; with `--no-entities`, that count should be zero. Removing the apple model from the test pack should increase `resources.items.missingModels`, not the missing-PNG count. The [sign integration tests](https://github.com/Linvin-1233/Blockscope/blob/main/crates/cli/tests/signs.rs) cover independent content switches and glyph pixels.

For byte comparisons, keep the build, input, assets, camera, and render options fixed and use `--backend cpu --precision exact`. GPUs and drivers can differ. `mesh` can use pack geometry, but OBJ writes only geometry and normals, and PLY writes geometry and vertex RGBA. Neither exports UVs or material files.

Commit only synthetic test assets. Do not commit client jars, resource packs, extracted textures or fonts, or private schematics. Follow the Minecraft EULA and the pack's license.
