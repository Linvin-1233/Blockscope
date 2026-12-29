---
title: "Cloudflare Workers"
description: "将无状态 CPU PNG 渲染器部署为 Cloudflare Workers HTTP 端点。"
---

`blockscope-worker` 在 CPU 上渲染 HTTP 请求体中的原始 `.litematic` 字节，默认返回 PNG；`format=report` 返回包含资源和实体诊断的 JSON。本页描述 v0.6.1 源码中的适配器，需单独构建和部署，不包含在 CLI 发布二进制中。

资源包可作为 Workers 静态资源，通过 `ASSETS` 绑定加载。ZIP 在内存中读取，无需文件系统。未配置资源包时，Worker 使用内置颜色目录表。

静态资源属于特定 Worker 部署版本。更换资源包需要重新构建和部署；本适配器不支持通过 R2 或其他对象存储在运行时选择资源包。

## 部署

前置条件为 Rust、`wasm32-unknown-unknown` 目标及已认证的 `cf` CLI。`cargo xtask worker` 在 `worker-build` 不可用时安装其 0.8.7 版本。

```bash
rustup target add wasm32-unknown-unknown
cargo xtask worker
cf deploy --prebuilt
```

`cargo xtask worker` 在 Windows、Linux 和 macOS 上均将 Cloudflare Build Output 写入 `.cloudflare/output/v0`。已认证用户可访问多个 Cloudflare 账户时，部署前需设置 `CLOUDFLARE_ACCOUNT_ID`。`just worker` 和 `just worker-deploy` 是这些命令的快捷入口。

### 打包资源包

将资源包放在仓库根目录的 `pack.zip`，或指定源文件路径：

```bash
RESOURCE_PACK=~/packs/vanilla.zip cargo xtask worker
cf deploy --prebuilt
```

Windows PowerShell 需要先设置环境变量：

```powershell
$env:RESOURCE_PACK = "C:\packs\vanilla.zip"
cargo xtask worker
cf deploy --prebuilt
```

构建将资源包复制到生成的 Worker 目录下的 `assets/pack.zip`，启用 `ASSETS`，并设置 `RESOURCE_PACK_PATH=/pack.zip`。`RESOURCE_PACK_PATH` 仅修改查找绑定，不会重命名生成的资源文件。使用自定义查找路径时，部署前必须将生成文件移至对应的静态资源路径：

```bash
RESOURCE_PACK_PATH=/packs/vanilla.zip cargo xtask worker
mkdir -p .cloudflare/output/v0/workers/default/assets/packs
mv .cloudflare/output/v0/workers/default/assets/pack.zip .cloudflare/output/v0/workers/default/assets/packs/vanilla.zip
cf deploy --prebuilt
```

此示例要求源资源包位于 `pack.zip`，或通过 `RESOURCE_PACK` 指定。每次构建都会重建生成的静态资源目录，因此重新构建后需再次移动文件。

`pack.zip` 已被 git 忽略，不应提交 Minecraft 资产。源资源包缺失时，构建生成仅使用内置颜色的 Worker 并输出警告。

静态资源单文件上限为 25 MiB，Free 方案最多 20,000 个文件，Paid 方案最多 100,000 个文件。适配器在构建时和运行时读取资源包时均执行 24 MiB 的压缩包上限检查；此上限不保证隔离实例有足够内存。完整客户端 jar 通常过大，应使用资源包 ZIP。

`cf deploy` 会输出 Worker URL：

```text
https://<worker>.<account-subdomain>.workers.dev
```

### 配置端点

编辑 `crates/worker/worker.config.json`：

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

构建时环境变量可覆盖配置：

```bash
ENDPOINT=/api/render ALLOWED_ORIGIN=https://example.com cargo xtask worker
```

`ENDPOINT` 必须以 `/` 开头、长度大于一个字符，且不能以 `/` 结尾；无效值回退到 `/render`。`ALLOWED_ORIGIN` 设置渲染和健康检查路由的 CORS 响应头，不提供身份认证。`RESOURCE_PACK_PATH` 为空字符串时，关闭贴图加载，仅使用内置颜色输出。`runWorkerFirst` 阻止直接公开静态资源；Worker 通过 `ASSETS` 读取资源包。

### CPU 限制

Workers Free 方案的 CPU 时间上限为 10 ms，不接受自定义上限。超过此预算的任务需要付费方案和足够的 CPU 时间配置。付费方案可在构建时设置上限：

```bash
CPU_MS=30000 cargo xtask worker
cf deploy --prebuilt
```

## API

向 `<endpoint>` 发送 `POST`，请求体为原始 `.litematic` 字节。默认端点为 `/render`。

| 查询参数           | 默认值         | 说明                                          |
| ------------------ | -------------- | --------------------------------------------- |
| `width`, `height`  | 512            | 1 到 1024；`width * height` 最多 1,048,576    |
| `supersample`      | 1              | 1 或 2                                        |
| `yaw`, `elevation` | 45, 30         | 角度；elevation 在 ±89.9 内                   |
| `background`       | transparent    | `#RRGGBB` 或 `#RRGGBBAA`                      |
| `lighting`         | `simple-ao-v1` | `simple-ao-v1` 或 `flat-v1`                   |
| `includeEntities` | `true` | 仅接受 `true` / `false`；控制普通实体和附件 |
| `includeBlockEntityDetails` | `true` | 仅接受 `true` / `false`；控制保留 NBT 的细节，包括告示牌文字 |
| `format` | `png` | `png` 或 `report`；后者只返回完整 JSON 报告，不含图片 |

```bash
curl -X POST "https://<worker>/render?width=512" \
  --data-binary @build.litematic \
  -o render.png
```

### PNG 输出

成功响应默认为 `image/png`。渲染包括仅有实体的场景及超出方块边界的几何。两个内容开关相互独立：关闭实体保留告示牌文字，关闭方块实体细节保留基础方块模型。必要的方块实体 NBT 仍受 NBT 上限约束。

缺少资源时，受支持的几何使用已声明的回退表示。诊断会标明资源缺失和世界上下文不可用。Worker 不从网络下载玩家皮肤。

### 渲染报告

使用相同 POST 请求体和查询选项，并添加 `format=report`，可获取完整的版本化报告：

```bash
curl -X POST "https://<worker>/render?width=512&format=report" \
  --data-binary @build.litematic \
  -o render-report.json
```

报告模式与 PNG 模式流式构建并光栅化同一场景，但仅返回 JSON。报告包含：

- `schemaVersion: 1` 及实际 `backend: "cpu"`。
- `renderBounds`、实际生效的 `content` 开关及实体和方块实体统计。
- 稳定的 `diagnostics`，包括 profile、资源缺失和世界上下文不可用诊断。
- 按方块、实体、物品和文字材质分类的 `resources` 诊断，包括缺失贴图路径。

报告不包含原始 NBT、贴图或图片缓冲。PNG 响应的 `X-Blockscope-Render-Report` 头说明报告获取方法；完整报告不存放在响应头中，也不会被截断。图片和报告均不缓存。

### 输出上限与错误

PNG 上限为 8 MiB，JSON 报告上限为 1 MiB。报告超限时，两种输出格式均返回 HTTP 413 和 `OUTPUT_LIMIT_EXCEEDED`，因此成功 PNG 对应的完整诊断始终可获取。`format=json` 不受支持，因为内嵌或 base64 编码 PNG 会重复占用图片内存。

非法布尔值拼写、未知格式及非法渲染选项返回 HTTP 400。输入、网格、页数和贴图预算超限返回 HTTP 413；损坏 NBT 返回 HTTP 422。两种输出使用相同的 JSON 错误契约：

```json
{
  "code": "MESH_LIMIT_EXCEEDED",
  "message": "...",
  "hint": null
}
```

### 健康检查与预检

`GET /health` 返回引擎状态，包括 `textures: true|false`。`OPTIONS` 处理 CORS 预检。配置资源包后，从包中解析方块模型和贴图；缺失贴图保留回退颜色。

## 资源限制

适配器上限为：输入 8 MiB、解压后 NBT 32 MiB、NBT 解码分配预算 64 MiB、64,000,000 个方块、合计 200,000 个网格四边形、800,000 个顶点、8,000 页、压缩资源包 24 MiB，以及 1,048,576 个输出像素（超采样最多 4,194,304 个像素）。资源准备和光栅化均为单线程。

解码后的方块、实体、物品和文字贴图共用 **8 MiB** 上限，为保留的 NBT、压缩资产、分批几何和光栅缓冲预留内存。超限返回 `ASSET_LIMIT`，不会通过关闭内容层满足限制。这些独立上限不保证所有项目同时接近上限时仍能放入 Cloudflare 的 128 MiB 隔离实例，必要时需减小输入、分辨率或资源包。

请求体和资源包按上限流式读取，不会完整缓冲超限内容。光栅器使用实际渲染边界与合并贴图，分批处理方块页及实体、告示牌文字等补充几何。WASM 构建对建页期间的临时几何另设上限，与整个场景的网格配额分开。密集页即使未使整个场景超过四边形总数上限，也可能返回 HTTP 413 和 `MESH_LIMIT_EXCEEDED`。渲染失败返回 JSON 错误，不返回残缺图片。

资源包和贴图解码消耗 CPU 与内存。压缩资源包缓存在隔离实例中；`RESOURCE_PACK_PATH` 变化时替换该缓存条目。解码后的模型和贴图仅在当前请求内使用。

## 前端集成

前端独立托管于 Cloudflare Pages、静态存储桶或其他 Worker，并调用渲染端点。浏览器直接请求要求 `ALLOWED_ORIGIN` 允许该前端来源。

```html
<input id="file" type="file" accept=".litematic" />
<button id="render">渲染</button>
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

前端是独立部署产物，不属于此 crate。文件以原始请求体发送，不使用 `multipart/form-data`；响应以 blob 读取。前端应提供 `width` 和 `height` 控件，允许调用方为大型结构减少 CPU 用量和像素数。

## 相关文档

- [服务模式](/zh/user/service)
- [限制与安全](/zh/user/limits)
- [部署说明](/zh/deployment)
- [English](/user/cloudflare-workers)
