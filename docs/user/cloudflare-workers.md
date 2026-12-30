---
title: "Cloudflare Workers"
description: "Deploy the stateless CPU PNG renderer as a Cloudflare Workers HTTP endpoint."
---

`blockscope-worker` renders raw `.litematic` bytes from the HTTP request body on the CPU. It returns a PNG by default; `format=report` returns JSON containing resource and entity diagnostics. This page describes the adapter in the v0.6.1 source. Build and deploy it separately; it is not included in the CLI release binaries.

A resource pack can be bundled as a Workers Static Asset and read through the `ASSETS` binding. The ZIP is loaded in memory without a filesystem. Without a pack, the Worker uses the built-in color catalog.

Static assets belong to a Worker deployment version. Replacing the pack requires rebuilding and redeploying. This adapter does not support runtime pack selection through R2 or another object store.

## Deploy

Prerequisites are Rust, the `wasm32-unknown-unknown` target, and an authenticated `cf` CLI. `cargo xtask worker` installs `worker-build` 0.8.7 if `worker-build` is not available.

```bash
rustup target add wasm32-unknown-unknown
cargo xtask worker
cf deploy --prebuilt
```

`cargo xtask worker` writes Cloudflare Build Output to `.cloudflare/output/v0` on Windows, Linux, and macOS. If the authenticated user has access to multiple Cloudflare accounts, set `CLOUDFLARE_ACCOUNT_ID` before deploying. `just worker` and `just worker-deploy` provide shortcuts for these commands.

### Bundle a resource pack

Place the pack at `pack.zip` in the repository root, or specify its source path:

```bash
RESOURCE_PACK=~/packs/vanilla.zip cargo xtask worker
cf deploy --prebuilt
```

On Windows PowerShell, set the environment variable first:

```powershell
$env:RESOURCE_PACK = "C:\packs\vanilla.zip"
cargo xtask worker
cf deploy --prebuilt
```

The build copies the pack to the generated Worker's `assets/pack.zip`, enables `ASSETS`, and sets `RESOURCE_PACK_PATH=/pack.zip`. `RESOURCE_PACK_PATH` changes only the lookup binding; it does not rename the generated asset. A custom lookup path requires moving the generated file to the matching asset path before deployment:

```bash
RESOURCE_PACK_PATH=/packs/vanilla.zip cargo xtask worker
mkdir -p .cloudflare/output/v0/workers/default/assets/packs
mv .cloudflare/output/v0/workers/default/assets/pack.zip .cloudflare/output/v0/workers/default/assets/packs/vanilla.zip
cf deploy --prebuilt
```

This example requires a source pack at `pack.zip` or a path supplied through `RESOURCE_PACK`. Each build recreates the generated assets directory, so the move must be repeated after rebuilding.

`pack.zip` is ignored by git. Do not commit Minecraft assets. A missing source pack produces a color-only Worker and a build warning.

Static assets allow 25 MiB per file and 20,000 files on Free (100,000 on Paid). The adapter enforces a 24 MiB compressed-pack cap at build time and while reading the pack at runtime. That cap does not guarantee sufficient isolate memory. A full client jar is usually too large; use a resource-pack ZIP.

The Worker URL is printed by `cf deploy`:

```text
https://<worker>.<account-subdomain>.workers.dev
```

### Configure the endpoint

Edit `crates/worker/worker.config.json`:

```json
{
  "assets": { "runWorkerFirst": true },
  "env": {
    "ASSETS": { "type": "assets" },
    "RESOURCE_PACK_PATH": { "type": "text", "value": "/pack.zip" },
    "ENDPOINT": { "type": "text", "value": "/render" },
    "ALLOWED_ORIGIN": { "type": "text", "value": "*" }
  }
}
```

Build-time environment variables override the configuration:

```bash
ENDPOINT=/api/render ALLOWED_ORIGIN=https://example.com cargo xtask worker
```

`ENDPOINT` must start with `/`, contain more than one character, and not end with `/`. An invalid value falls back to `/render`. `ALLOWED_ORIGIN` sets the CORS response header for the render and health routes; it is not authentication. An empty `RESOURCE_PACK_PATH` disables texture loading and selects color-only output. `runWorkerFirst` prevents direct public asset serving; the Worker reads the pack through `ASSETS`.

### CPU limits

The Workers Free plan has a 10 ms CPU limit and rejects custom limits. Workloads that exceed this budget require a paid plan with a sufficient configured CPU limit. On a paid plan, set the limit at build time:

```bash
CPU_MS=30000 cargo xtask worker
cf deploy --prebuilt
```

## API

`POST <endpoint>` with the raw `.litematic` bytes. The default endpoint is `/render`.

| Query              | Default        | Notes                                         |
| ------------------ | -------------- | --------------------------------------------- |
| `width`, `height`  | 512            | 1 to 1024; `width * height` at most 1,048,576 |
| `supersample`      | 1              | 1 or 2                                        |
| `yaw`, `elevation` | 45, 30         | Degrees; elevation within ±89.9               |
| `background`       | transparent    | `#RRGGBB` or `#RRGGBBAA`                      |
| `lighting`         | `simple-ao-v1` | `simple-ao-v1` or `flat-v1`                   |
| `includeEntities` | `true` | Exactly `true` or `false`; ordinary entities and their attachments |
| `includeBlockEntityDetails` | `true` | Exactly `true` or `false`; retained-NBT details, including sign text |
| `format` | `png` | `png` or `report`; `report` returns complete JSON metadata, not image bytes |

```bash
curl -X POST "https://<worker>/render?width=512" \
  --data-binary @build.litematic \
  -o render.png
```

### PNG output

Successful responses default to `image/png`. Rendering includes entity-only scenes and geometry outside the block bounds. The content switches are independent: disabling entities preserves sign text, and disabling block-entity details preserves base block models. Necessary block-entity NBT remains subject to the NBT limits.

Without assets, supported geometry uses declared fallbacks. Diagnostics identify missing assets and unavailable world context. Player skins are not fetched from the network.

### Render report

Repeat the same POST body and query options with `format=report` to retrieve the complete versioned report:

```bash
curl -X POST "https://<worker>/render?width=512&format=report" \
  --data-binary @build.litematic \
  -o render-report.json
```

Report mode streams and rasterizes the same scene as PNG mode but returns only JSON. The report includes:

- `schemaVersion: 1` and the actual `backend: "cpu"`.
- `renderBounds`, effective `content` switches, and entity/block-entity statistics.
- Stable `diagnostics`, including profile, missing-resource, and unavailable-world-context diagnostics.
- Typed `resources` diagnostics for block, entity, item, and text materials, including missing texture paths.

The report excludes raw NBT and texture/image buffers. PNG responses expose `X-Blockscope-Render-Report`, which describes how to request the report. The complete report is neither stored in headers nor truncated. Images and reports are not cached.

### Output limits and errors

PNG output is capped at 8 MiB; report JSON is capped at 1 MiB. An oversized report makes either output format fail with HTTP 413 and `OUTPUT_LIMIT_EXCEEDED`, so a successful PNG always has retrievable complete diagnostics. `format=json` is unsupported because embedding or base64-encoding a PNG would duplicate image memory.

Invalid boolean spellings, unknown formats, and invalid render options return HTTP 400. Input, mesh, page, and texture budget failures return HTTP 413; malformed NBT returns HTTP 422. Both formats use the same JSON error contract:

```json
{
  "code": "MESH_LIMIT_EXCEEDED",
  "message": "...",
  "hint": null
}
```

### Health and preflight

`GET /health` returns engine status, including `textures: true|false`. `OPTIONS` handles CORS preflight. When a pack is configured, block models and textures are resolved from it; missing textures retain their fallback color.

## Resource limits

The adapter limits are 8 MiB input, 32 MiB decompressed NBT, a 64 MiB decoded NBT allocation budget, 64,000,000 blocks, 200,000 combined mesh quads, 800,000 vertices, 8,000 pages, a 24 MiB compressed resource pack, and 1,048,576 output pixels (4,194,304 supersampled pixels). Resource preparation and rasterization are single-threaded.

Decoded block, entity, item, and text textures share an **8 MiB** cap, reserving isolate memory for retained NBT, compressed assets, geometry batches, and raster buffers. Exceeding the cap returns `ASSET_LIMIT`; the Worker does not disable content layers to fit. These individual caps do not guarantee that every maximum-sized combination fits Cloudflare's 128 MiB isolate. Inputs, resolution, or packs may need to be smaller.

Request and pack bodies are read as capped streams; oversized bodies are rejected without buffering them in full. The rasterizer uses the actual render bounds and merged textures while consuming batches of block pages and supplemental geometry, including entities and sign text. The WASM build uses a 32,768-quad work threshold to group block pages. A denser page is built alone and must fit the remaining scene mesh quota. Supplemental geometry is replayed in batches of at most 4,096 quads. Rendering failures return JSON errors instead of partial images.

Pack and texture decoding consume CPU and memory. The compressed pack source is cached within the isolate; changing `RESOURCE_PACK_PATH` replaces that entry. Decoded models and textures belong to the current request.

## Frontend integration

Host the UI separately on Cloudflare Pages, a static bucket, or another Worker, and call the render endpoint. Direct browser requests require an `ALLOWED_ORIGIN` value that permits the frontend's origin.

```html
<input id="file" type="file" accept=".litematic" />
<button id="render">Render</button>
<img id="out" alt="" />

<script>
  const endpoint = "https://<worker>/render";

  document.querySelector("#render").addEventListener("click", async () => {
    const file = document.querySelector("#file").files[0];
    if (!file) return;

    const response = await fetch(`${endpoint}?width=512&height=512`, {
      method: "POST",
      headers: { "content-type": "application/octet-stream" },
      body: file,
    });

    if (!response.ok) {
      const error = await response.json();
      throw new Error(`${error.code}: ${error.message}`);
    }

    const url = URL.createObjectURL(await response.blob());
    document.querySelector("#out").src = url;
  });
</script>
```

The frontend is a separate deployment artifact, outside this crate. Send the file as the raw request body, not `multipart/form-data`, and read the response as a blob. Expose `width` and `height` controls to let callers reduce CPU use and pixel counts for large structures.

## Related documentation

- [Service Mode](/user/service)
- [Limits and Security](/user/limits)
- [Deployment](/deployment)
- [中文](/zh/user/cloudflare-workers)
