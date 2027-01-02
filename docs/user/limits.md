---
title: "Limits and Security"
description: "Sample-count calculations, resource caps, and security requirements for uploaded schematics."
---

## Output dimensions and sample counts

The renderer checks both the output dimensions and the total sample count. The sample count is `width × height × supersampling factor²`.

Local stills accept 33–32768 pixels per side. `blockscope model.litematic --size 16k` writes 15360×8640; `--size 32k` writes 30720×17280. Both default to 2× sampling. `--size 32768 --ss 4` writes the largest square PNG. These sizes do not require `--force-limits`. `--ss` is short for `--supersample`. For multiple angles, add `--views 45,225`.

On a Ryzen 9 9900X at 2× sampling, a 32K small house took 0.71 seconds, peaked at 94 MiB and produced an 18 MB PNG. S1 Heavy took 2.63 seconds, peaked at 113 MiB and produced a 307 MB PNG. Larger scenes may need more. The default CPU stream sends large images to the encoder in batches of up to 32 MiB. A viewer may still need about 2 GiB for decoded RGBA pixels alone (4 GiB for the largest square). Some viewers cannot open these files.

Only these two scenes were timed, once each per size. Compared with the previous renderer, draw time at 1024 fell by 0.1 ms for the house and 1.6 ms for S1 Heavy. At 4K it fell by 0.1 ms for the house and rose by 0.2 ms for S1 Heavy. The PNGs at both existing sizes were byte-identical.

Above 33,554,432 **output pixels**, the default CPU renderer draws and compresses batches of rows. Terminal output and `--no-file` are unavailable there. Smaller images, including `--size 8k`, keep their existing save behavior.

Above 33,554,432 **samples**, `auto` uses the CPU. If either side exceeds 4096, a single PNG with `--stream-mesh off` keeps the mesh and automatically draws 64 rows at a time. At width 32768 with 4× sampling, 64 is also the maximum `--band-rows`. GPU and unbanded `--quantize-mesh` must fit the sample budget even with `--force-limits` at these sizes. `--size 8k --ss 1` fits; the GPU must also support the sampled dimensions and readback buffer. Service, supervisor, Worker, animation and library defaults are unchanged.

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
| Output size | 4096 pixels per side, 16,777,216 pixels total; local stills: 32768 per side, 1,073,741,824 total |
| Supersampling | 33,554,432 samples by default; up to 17,179,869,184 for local tiled or banded stills, subject to the per-band limit above |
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
