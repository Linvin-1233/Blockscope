---
title: "Cloudflare Workers"
description: "Deploy the stateless CPU PNG renderer as a Cloudflare Workers HTTP endpoint."
---

The `blockscope-worker` crate exposes the CPU renderer as a stateless HTTP endpoint. It accepts a `.litematic` body and renders a PNG in a single request.

A resource pack can be bundled as a Workers Static Asset and read through the `ASSETS` binding. The pack ZIP is loaded in memory, so the Worker still does not need a filesystem. Without a pack, the Worker falls back to the built-in color catalog.

Static assets are bundled with each Worker version. To change the pack, rebuild and redeploy; runtime pack selection needs R2 or another object store, which this adapter does not support yet.

## Deploy

Prerequisites: Rust, the `wasm32-unknown-unknown` target, and an authenticated `cf` CLI. `cargo xtask worker` installs `worker-build` 0.8.7 on first use.

```bash
rustup target add wasm32-unknown-unknown
cargo xtask worker
cf deploy --prebuilt
```

`cargo xtask worker` writes the Cloudflare Build Output to `.cloudflare/output/v0` and runs the same way on Windows, Linux, and macOS. If the account has more than one account, set `CLOUDFLARE_ACCOUNT_ID` before deploying. `just worker` and `just worker-deploy` run the same commands.

### Bundle a resource pack

Put the pack at `pack.zip` in the repository root, or point at it explicitly:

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

The build copies the pack to the Worker's `assets/` directory, enables the `ASSETS` binding, and exposes it internally at `/pack.zip`. The committed default is `RESOURCE_PACK_PATH=/pack.zip`; override the URL without moving the file:

```bash
RESOURCE_PACK_PATH=/packs/vanilla.zip cargo xtask worker
```

`pack.zip` is ignored by git. Do not commit Minecraft assets. If the file is missing, the build produces a color-only Worker and logs a warning.

Limits: static assets allow 25 MiB per file and 20,000 files on Free (100,000 on Paid). This adapter caps the pack at 24 MiB so the runtime check fails before the isolate runs out of memory. A full client jar is usually too large; use a resource-pack ZIP.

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

Or override at build time without editing the file:

```bash
ENDPOINT=/api/render ALLOWED_ORIGIN=https://example.com cargo xtask worker
```

`ENDPOINT` must start with `/`. `ALLOWED_ORIGIN` controls the CORS header for the render and health routes. Setting `RESOURCE_PACK_PATH` to an empty string disables texture loading and forces color-only output. `runWorkerFirst` keeps the pack off the public asset routes; the Worker reads it through `ASSETS`.

### CPU limits

The Workers Free plan uses a 10 ms CPU limit and rejects custom limits. Small previews can finish, but larger structures need a paid plan. On a paid plan, add a CPU limit at build time:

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

Successful responses default to `image/png`, including entity-only scenes and geometry outside the block bounds. The two content switches are independent: disabling entities does not disable sign text, and disabling block-entity details keeps the base block models. Necessary block-entity NBT is retained under the existing NBT limits. Without assets, supported geometry uses declared fallbacks; missing assets and unavailable context are reported, not presented as complete rendering. Player skins are never fetched from the network.

To retrieve the full versioned render report, repeat the same POST body and query options with `format=report`:

```bash
curl -X POST "https://<worker>/render?width=512&format=report" \
  --data-binary @build.litematic \
  -o render-report.json
```

This mode prepares and rasterizes the same complete geometry but returns only JSON. It includes `schemaVersion: 1`, actual `backend: "cpu"`, `renderBounds`, the `content` switches, entity/block-entity statistics, stable `diagnostics`, and typed `resources` diagnostics (block/entity/item/text materials and missing texture paths). Profile, missing-resource and unavailable-world-context diagnostics remain accessible there. It contains neither raw NBT nor texture/image buffers. The default PNG response exposes an `X-Blockscope-Render-Report` header describing this opt-in contract; the full report is not squeezed into headers or silently truncated. No report or image cache is used.

PNG output is capped at 8 MiB; report JSON is capped at 1 MiB. A report that exceeds its cap fails either output format with HTTP 413 and `OUTPUT_LIMIT_EXCEEDED`, rather than producing a PNG whose complete diagnostics cannot be retrieved. `format=json` is not supported: embedding or base64-encoding the PNG would duplicate image memory. Invalid boolean spellings, unknown formats and invalid render options return HTTP 400. Input, mesh, page and texture budget failures return HTTP 413; malformed NBT returns HTTP 422. Both formats use the same JSON error contract:

```json
{
  "code": "MESH_LIMIT_EXCEEDED",
  "message": "...",
  "hint": null
}
```

`GET /health` returns engine status, including `textures: true|false`. `OPTIONS` handles CORS preflight. When a pack is configured, block models and textures are resolved from it; missing textures keep their fallback color.

Limits: 8 MiB input, 32 MiB decompressed NBT, 64 MiB decoded NBT allocation budget, 64,000,000 blocks, 200,000 combined mesh quads, 800,000 vertices, 8,000 pages, 24 MiB compressed resource pack, and 1,048,576 output pixels (4,194,304 supersampled pixels). Resource preparation and rasterization are single-threaded. The aggregate decoded block/entity/item/text texture cap is **8 MiB**, conservatively reserving isolate memory for retained NBT, compressed assets, complete geometry and raster buffers. Exceeding it fails with `ASSET_LIMIT`; the Worker never disables a layer to fit. These individual caps do not guarantee that every maximum-sized combination fits Cloudflare's 128 MiB isolate; use smaller inputs/resolution or packs when necessary.

Request and pack bodies are read as capped streams, so oversized bodies are rejected rather than buffered in full. Raster streaming receives the complete prepared mesh, merged textures and actual render bounds; it does not rebuild a block-only subset. Missing temporary storage or another rendering failure is an explicit JSON error, not a successful incomplete image. Decoding a pack and its textures costs CPU and memory; the parsed material set is cached in the isolate, and a changed `RESOURCE_PACK_PATH` replaces that cache entry.

## Build a frontend

Host the UI separately (Cloudflare Pages, a static bucket, or another Worker) and call the render endpoint. CORS is enabled, so no proxy is required.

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

Keep the frontend out of this crate: it is a separate deployment artifact. Send the file as the raw request body (not `multipart/form-data`) and read the response as a blob. For large structures, expose the `width`/`height` controls so callers can stay within the CPU and pixel budgets.

## See Also

- [Service Mode](/user/service)
- [Limits and Security](/user/limits)
- [Deployment](/deployment)
- [中文](/zh/user/cloudflare-workers)
