---
title: "Limits and Security"
description: "Sample-count calculations, resource caps, and security requirements for uploaded schematics."
---

## Output dimensions and sample counts

The renderer checks both the output dimensions and the total sample count. The sample count is `width × height × supersampling factor²`.

At the default 2× supersampling, a 4096 × 4096 PNG requires 67,108,864 samples, twice the default limit. `--supersample 1` retains the output dimensions and reduces the sample count to 16,777,216.

## Default limits

| Resource | Limit |
| --- | --- |
| Input file | 64 MiB, regular files only |
| Decompressed NBT | 512 MiB |
| Memory allocated during NBT decoding | 512 MiB |
| NBT nesting depth and tag count | 64 levels and 4,000,000 tags |
| Individual NBT values | 1 MiB per string, 4,000,000 entries per list, 64,000,000 elements per array |
| Regions and coordinates | 1,024 regions, coordinates within ±30,000,000 |
| Volume | 100,000,000 blocks per region, 200,000,000 across all regions |
| Palette entries, block entities, entities, and pending ticks | 1,000,000 of each per region |
| Block mesh | 5,000,000 quads, 20,000,000 vertices, and 65,536 pages |
| Output size | 4096 pixels per side, 16,777,216 pixels total |
| Supersampling | 33,554,432 samples |
| Request | 64 views and 256 threads |
| Textures and assets | 2048 × 2048 pixels per texture, 256 MiB of decoded textures in total, 8 MiB per asset |

Blockscope lowers the quad and vertex limits when available memory is low. `blockscope capacity --json` reports recommendations for the current environment.

## `--force-limits` scope

Use this flag only for trusted input with sufficient memory available. It raises limits on file size, decompressed NBT, NBT allocations, region volume, mesh size, and pixel counts. It raises the region limit from 1,024 to 4,096 and the NBT tag limit to 100,000,000. For `animate`, it skips the 60-second and 1,800-frame checks.

The per-array limit rises from 64,000,000 elements to the NBT format maximum of 2,147,483,647. Byte, int, and long arrays still require the full payload in the decompressed input before allocation. The list limit is unchanged.

Thread, texture, NBT depth, and 4096-pixel dimension limits still apply. Keep the defaults for uploads. Raising the limits can exhaust memory.

## Accepting uploads

`serve` and `supervise` communicate only over standard input and output. Callers can specify file paths, so run workers under a dedicated low-privilege account. Validate input paths, output directories, and resource packs in the calling application. Reject directories, named pipes, and device files as schematic inputs.

Client jars and resource packs must be supplied separately. The repository does not distribute Minecraft assets.

## Error codes

| Code | What to check |
| --- | --- |
| `INPUT_TOO_LARGE` | Input size and decompressed data size |
| `INVALID_REQUEST` | Request format, absolute paths, and file type |
| `INVALID_RENDER_OPTIONS` | Dimensions, lighting, background, thread count, and conflicting options |
| `OUTPUT_TOO_LARGE` | Dimensions, sample count, or pixel buffer budget |
| `MESH_LIMIT_EXCEEDED`, `PAGE_LIMIT_EXCEEDED` | Block mesh size and page count |
| `ENTITY_MESH_LIMIT` | Entity count, quads, vertices, and pages in the entity mesh |
| `INVALID_NBT`, `INVALID_LITEMATIC` | File integrity and format version |
| `ASSET_SOURCE_REQUIRED` | Whether `materials` received a client jar, asset directory, or resource pack |

Corrective actions are listed in [troubleshooting](/user/troubleshooting). [Engine protocol v6](/engine-protocol) defines which errors permit retries.

[CLI reference](/user/cli) · [Service mode](/user/service) · [简体中文](/zh/user/limits)
