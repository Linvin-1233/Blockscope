---
title: "Limits and Security"
description: "Sample-count calculations, resource caps, and security requirements for uploaded schematics."
---

## Output dimensions and sample counts

The renderer checks both the output dimensions and the total sample count. The sample count is `width × height × supersampling factor²`.

Local stills accept 33–8192 pixels per side. `blockscope model.litematic --size 8k` produces 7680×4320 at 2× sampling by default. `--size 8192 --ss 4` produces a square PNG without requiring `--force-limits`. `--ss` is short for `--supersample`. An 8192² RGBA image alone takes 256 MiB. The default CPU stream resolves small tiles. DDA and CPU bands allow up to 256 rows per band at 8192 pixels wide and 4× sampling.

Above 33,554,432 samples, `auto` uses the CPU. If either side exceeds 4096, a single PNG with `--stream-mesh off` keeps the mesh and automatically draws 64 rows at a time. For multiple views use default CPU streaming. Full-frame modes such as GPU and `--quantize-mesh` must fit the sample budget even with `--force-limits` at these new sizes. `--size 8k --ss 1` fits; the GPU must also support the sampled dimensions and readback buffer. Service, Worker, animation and library defaults are unchanged.

## Default limits

| Resource | Limit |
| --- | --- |
| Input file | 64 MiB, regular files only |
| Decompressed NBT | 16 GiB for local `blockscope FILE` and `bench`, 512 MiB otherwise |
| Memory allocated during NBT decoding | 512 MiB |
| NBT nesting depth and tag count | 64 levels and 4,000,000 tags |
| Individual NBT values | 1 MiB per string, 4,000,000 entries per list, 64,000,000 elements per array |
| Regions and coordinates | 1,024 regions, coordinates within ±30,000,000 |
| Volume | 100,000,000 blocks per region, 200,000,000 across all regions |
| Palette entries, block entities, entities, and pending ticks | 1,000,000 of each per region |
| Block mesh | 5,000,000 quads, 20,000,000 vertices, and 65,536 pages |
| Output size | 4096 pixels per side, 16,777,216 pixels total; local stills: 8192 per side, 67,108,864 total |
| Supersampling | 33,554,432 samples by default; up to 1,073,741,824 for local tiled or banded stills, subject to the per-band limit above |
| Request | 64 views and 256 threads |
| Textures and assets | 2048 × 2048 pixels per texture, 256 MiB of decoded textures in total, 8 MiB per asset |

Blockscope lowers the quad and vertex limits when available memory is low. `blockscope capacity --json` reports recommendations for the current environment.

## `--force-limits` scope

For oversized local schematics the error retains its code and suggests `--force-limits` when applicable. For a trusted file, `blockscope model.litematic --size 4096 --force-limits` raises the page budget for the entire scene, including double-chest lookups. Signs and other block-entity details stay enabled.

Use this flag only for trusted input with sufficient memory available. It allows up to 1 TiB each for the input and decompressed NBT, 8 GiB for retained NBT data, and 1,000,000,000 tags. It removes the region count limit and raises the volume, mesh and pixel limits. For `animate`, it skips the 60-second and 1,800-frame checks.

Each NBT list or array and each region's entity list can contain up to 2,147,483,647 entries (`i32::MAX`). Separate limits on block entities, palette entries and pending ticks still apply.

Thread, texture, NBT depth and per-side limits still apply. Keep the defaults for uploads. Raising the limits can exhaust memory.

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
