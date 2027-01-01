---
title: "Troubleshooting"
description: "Diagnose rendering, asset, resource-limit, and service-mode failures."
---

## Option availability

```sh
blockscope --version
blockscope --help
```

[Release v0.6.1](/user/features) includes `--band-rows`, `--no-entities`, and experimental `dda` rendering. If these options are missing from the help output, check that `PATH` is not selecting an older binary.

For source builds, run `target/release/blockscope` directly (`target\release\blockscope.exe` on Windows) to avoid selecting an older binary on `PATH`.

## File parsing and incomplete geometry

```sh
blockscope validate model.litematic
blockscope inspect model.litematic --json
```

For `INVALID_NBT` or `INVALID_LITEMATIC`, check file integrity and whether the file uses a supported `.litematic` version. If parsing succeeds but geometry is incomplete, inspect `regions` and `diagnostics` for overlapping regions, metadata mismatches, and skipped entities or ticks.

`blockscope stats model.litematic --json` reports block counts. Each block state is counted separately.

## Solid colors and missing textures

If no readable client jar is found, Blockscope warns and uses built-in colors. To isolate asset failures, render with a client jar matching the schematic's game version and omit custom packs:

```sh
blockscope model.litematic --client-jar client.jar --output vanilla.png
blockscope materials model.litematic --client-jar client.jar --json
```

`ASSET_SOURCE_REQUIRED` means `materials` has no asset source to inspect. Supply `--client-jar`, `--assets`, or a self-contained `--resource-pack`. Missing textures can result from a client jar version mismatch or an incomplete overlay pack. If the vanilla render is correct but the custom render is not, compare the results as described in [materials and resource packs](/user/materials).

Ordinary sign text is supported. For missing text, check font assets and remove `--ignore-block-entity-nbt` or `--no-block-entity-details`. `--no-entities` does not hide sign text.

## Resource limits and rendering time

`blockscope capacity --json` reports available resources. Reduce concurrency and establish a single-view baseline at lower resolution and sampling before increasing either:

```sh
blockscope model.litematic --width 512 --height 512 --supersample 1 --output small.png
```

Lower resolution reduces pixel buffer memory, not mesh size. Select the corrective action by error code:

| Code | Action |
| --- | --- |
| `INPUT_TOO_LARGE` | Check file integrity, input size, and decompressed data size. Resolution does not change input size. |
| `OUTPUT_TOO_LARGE` | Check dimensions and [sample counts](/user/limits). For a 4096 × 4096 PNG, use default CPU streaming or `--ss 1` on full-buffer paths. If the pixel budget cannot hold one row, increase `--pixel-budget-mib` or reduce the width. |
| `MESH_LIMIT_EXCEEDED`, `PAGE_LIMIT_EXCEEDED`, `ENTITY_MESH_LIMIT` | Split the structure. `mesh --greedy-mesh` can reduce coplanar repeated block geometry. |
| `INVALID_RENDER_OPTIONS: threads` | `--threads` or request `threads` must not exceed 256. |
| `BACKEND_UNAVAILABLE` | Use `--backend auto` or `--backend cpu`. For GPU rendering, check build support, drivers, and hardware. |
| `DDA_REPLACEMENT_UNSUPPORTED` | Use `--backend cpu` for scenes that replace base block geometry. |

For input or block-mesh limits, `--force-limits` is an option only for trusted input with sufficient memory. It does not remove all [resource limits](/user/limits).

## MP4 and GIF export failures

- `FFMPEG_NOT_FOUND` or `FFMPEG_VERSION_UNSUPPORTED`: run `ffmpeg -version` and verify version 4.4 or later. Put ffmpeg on `PATH` or pass its executable path through `--ffmpeg` to `animate`, `serve`, or `supervise`.
- `ENCODER_UNAVAILABLE`: the requested hardware encoder is not compiled in, unavailable, or unable to handle the output size. For MP4, use `--encoder auto` or `--encoder software`.
- `ANIMATION_INVALID`: check strictly increasing keyframe times, duration covering the final keyframe, and fps within 1–60. MP4 requires even dimensions and an opaque background.

## Service responses and output files

If `hello` is missing, inspect worker standard error, startup options, and asset paths. If `hello` arrives but no result follows, check newline termination, absolute input/output paths, and write permissions on `outputDir` for the container or service user.

For `PROTOCOL_MISMATCH`, upgrade the worker or update the client to support the advertised version. See [service mode](/user/service) for request examples.

## Diagnostic commands

```bash
blockscope validate model.litematic
blockscope inspect model.litematic --json
blockscope stats model.litematic --json
blockscope materials model.litematic --client-jar client.jar --json
blockscope capacity --json
```

These commands check file validity, the manifest, block counts, asset coverage, and available capacity. Video export additionally requires `ffmpeg -version` to report version 4.4 or later.

## Issue reports

Include the following in an [issue](https://github.com/Linvin-1233/Blockscope/issues):

- Operating system, installation method, and `blockscope --version`.
- Rust version and commit ID for source builds.
- The full command or protocol request, with private paths and sensitive information removed.
- Actual and expected behavior.
- Error code and relevant standard error.
- A minimal, shareable synthetic fixture when possible.

For security issues, contact the maintainer through the GitHub profile rather than disclosing sensitive details in a public issue.

## Related documentation

- [Limits and Security](/user/limits)
- [Service Mode](/user/service)
- [中文](/zh/user/troubleshooting)
