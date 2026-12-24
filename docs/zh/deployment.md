---
title: "部署"
description: "发布二进制、GPU 与视频要求、容器、CI、包发布及容量规划。"
---

引擎是单个基本静态链接的二进制文件，没有强制依赖的运行时服务；MP4/GIF 导出可选调用外部 ffmpeg。它在 Linux、macOS、容器和 Windows 上的运行方式相同。

## 发布二进制

带标签的版本会发布 Linux、macOS 和 Windows 独立二进制：Linux x86_64/aarch64 的静态 musl 归档、Linux x86_64 的 glibc GNU 归档、macOS 归档，以及链接静态 CRT 的 Windows 归档。二进制下载、校验和验证及桌面安装程序指南见[安装与快速开始](/zh/user/getting-started)。

发布产物遵循以下平台能力矩阵：

| 平台 | 主要 GPU 后端 | GPU 功能 | 回退 |
| --- | --- | --- | --- |
| Windows x64 (MSVC) | D3D12、Vulkan | 启用 | CPU |
| macOS arm64 / x64 | Metal | 启用 | CPU |
| Linux x86_64 GNU | Vulkan | 启用 | CPU |
| Linux x86_64/aarch64 musl | 无 | 禁用 | CPU |
| wasm / Cloudflare Workers | 无 | 禁用 | CPU |

所有产物的默认后端都是 `auto`。只有策略预测 GPU 更快时才选择硬件 GPU；如果适配器、驱动、精度保护或显存预算不满足要求，则在产生输出之前回退到 CPU。`--backend cpu` 是字节级一致的参考实现，也是显式覆盖选项。

静态 musl 二进制无法在运行时加载 Vulkan 加载器，Worker 隔离环境也没有 GPU。这些是平台限制，不是缺失的代码路径。Linux 容器需要 GPU 设备透传和驱动包；构建镜像时使用 `--build-arg GPU=1` 编译该功能。Windows、macOS 和 Linux GNU 用户也可以用 `--features gpu` 从源码构建。

引擎将适配器显存的 60% 用作工作预算。Linux 从 sysfs 读取该值；Windows 和 macOS 使用保守的下限值，除非运维人员设置了 `BLOCKSCOPE_GPU_VRAM_BYTES`。`WGPU_BACKEND` 限制 wgpu 后端（例如 `vulkan` 或 `dx12`）。GPU 输出因厂商而异，不保证字节级一致；见[渲染与 PNG 输出](/zh/rendering#gpu-后端)。

## 发布版本

1. 在 `CHANGELOG.md` 和 `CHANGELOG.en.md` 的 `## [Unreleased]` 下编写面向用户的说明。任一部分为空时，`just bump` 都会拒绝运行，因为发布正文来自该配方创建的版本章节。
2. 在 `main` 分支的干净工作树中运行 `just bump patch`（也支持 `minor` 或 `major`）。该配方会提升 `Cargo.toml` 中的 `[workspace.package] version`、刷新 `Cargo.lock`、更新声明当前版本的文档、将未发布说明移至新版本标题下，然后提交 `chore: bump to vX.Y.Z` 并创建附注标签。
3. 同时推送两者：`git push origin main vX.Y.Z`。标签会启动 `.github/workflows/release.yml` 以发布 GitHub Release 二进制，并启动 `.github/workflows/publish-crates.yml` 以发布到 crates.io。

`docs/user/getting-started.md` 及其中文对应文件 `docs/zh/user/getting-started.md` 中带版本号的下载示例指向上一个已发布版本；新版本可用后应更新这些示例。

## 视频编码

MP4 和 GIF 导出使用外部 ffmpeg 可执行文件；发布二进制不捆绑 ffmpeg，也不链接 `libav*`。在主机上安装 ffmpeg 4.4 或更新版本并将其加入 `PATH`，或向 `animate`、`serve`、`supervise` 传入 `--ffmpeg /path/to/ffmpeg`。监督进程只解析一次路径，并将其传给所有工作进程。请求不能覆盖可执行文件路径。

默认选项是 `--encoder auto`。它会按请求的输出尺寸探测硬件编码器，并回退到 libx264。显式选择硬件编码器需要匹配的驱动和设备：

- NVENC 需要受支持的 NVIDIA 驱动和 GPU。
- Quick Sync 需要 Intel 媒体驱动和可用设备。
- AMF 需要 AMD 驱动和运行时 DLL。
- VideoToolbox 是 macOS 的原生路径。
- VAAPI 使用 `/dev/dri/renderD128`；需要将渲染节点传入容器并安装厂商驱动。

硬件编码是可选项。CPU 光栅器加 libx264 是可复现配置，也是质量比较的参考。

## 容器部署

容器镜像只包含 `blockscope`，不含外部运行时依赖或资源。客户端 jar、资源包和任务目录必须在运行时挂载。对于视频任务，请在派生镜像中安装 ffmpeg，或在运行时挂载；默认镜像保持精简，不包含 ffmpeg。

容器构建命令、卷挂载、工作进程执行和监督进程配置见 [Docker 指南](/zh/user/docker)和[服务模式](/zh/user/service)。

部署前务必使用 `blockscope capacity`，对照主机的 cgroup 限制验证容器资源配置。

## Cloudflare Workers

`blockscope-worker` crate 在 Worker 中提供无状态 HTTP API。它接收 `.litematic` 请求体并返回 PNG；配置了内置资源包时会使用该资源包。部署、端点配置、CPU 限制及前端集成见 [Cloudflare Workers](/zh/user/cloudflare-workers)。

## 通过 WSL 使用 Linux

配合 Docker Desktop 的 WSL2 或普通 Ubuntu 发行版，就足以进行本地 Linux 检查：

```bash
cd /mnt/<drive>/path/to/Blockscope
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_TARGET_DIR=/tmp/litematic-target

cargo test --workspace
cargo run -p blockscope-cli --release -- capacity --json
```

如需不使用 Docker 验证感知 cgroup 的资源配置，可使用临时 systemd 作用域：

```bash
sudo systemd-run --scope -p MemoryMax=1G -p CPUQuota=100% -- \
  /tmp/litematic-target/release/blockscope capacity --json
```

预期输出：`cores: 1`、`cpuQuotaMilli: 1000`、`memoryLimitBytes: 1073741824`、`suggestedWorkers: 1`、`suggestedThreads: 1`，默认档位为 `1024x1024 @ ss1`。

## CI

`.github/workflows/ci.yml` 运行四类任务：

- `test` 在 `ubuntu-latest`、`windows-latest` 和 `macos-latest` 上运行：fmt、带 `-D warnings` 的 clippy、完整工作区测试套件，以及 GPU 功能编译（`just check-gpu`）。
- `wasm` 在 `ubuntu-latest` 上运行：针对 Worker 目标执行 clippy，该目标始终仅使用 CPU。
- `container` 在 `ubuntu-latest` 上运行：构建 CPU 镜像，然后在 `--cpus=1 --memory=1g` 限制下运行 `capacity` 和协议冒烟测试，使每次推送都会覆盖 cgroup 解析。
- `installer` 在 `windows-latest` 上运行：构建启用 GPU 的静态二进制和 MSI，执行安装/卸载生命周期测试，并上传产物。

硬件一致性和性能测试不属于默认托管运行器的门禁，因为这些运行器没有 GPU。请在有适配器的机器上运行 `cargo test -p blockscope-render --features gpu --test gpu`；没有适配器时，测试会输出 `BACKEND_UNAVAILABLE` 并跳过。发布验证请使用自托管 GPU 运行器。

`.github/workflows/release.yml` 在 `v*` 标签上运行：检查标签是否匹配 `[workspace.package] version`，根据 `CHANGELOG.md` 创建 GitHub Release，并上传六个平台归档及其 sha256 文件，以及 Windows MSI 和它的校验和。Windows、macOS 和 Linux GNU 归档启用 GPU 功能；musl 归档保持仅 CPU。手动运行工作流会以 `dry-run` 构建并打包相同目标；MSI 发布步骤只在推送标签时运行，因此可以在第一个标签存在之前验证流水线。

## crates.io

`.github/workflows/publish-crates.yml` 从不可变的发布标签发布工作区 crate，绝不从本地工作树发布。上传任何内容之前，它会检出精确标签，并要求满足以下全部条件：

- 工作树干净；
- 标签存在于 `origin`，且指向已检出的提交；
- 标签提交是 `origin/main` 的祖先；
- `cargo xtask verify-tag` 确认标签匹配 `[workspace.package] version`；
- 该提交上的 `just check` 通过。

随后，发布脚本 `.github/scripts/publish-crates.sh` 按依赖顺序使用 `cargo publish --locked` 发布 crate。它会跳过 crates.io 上已有的版本，因此部分完成或失败的运行可以安全重跑。它也会检查每个可发布的工作区成员是否位于显式允许列表中，防止意外发布新添加的 crate。尚未准备好发布到 crates.io 的工作区成员必须设置 `publish = false`，或不包含在发布标签中；否则允许列表检查会停止工作流。

首次发布每个 crate 名称时，创建带有 `publish-new` 和 `publish-update` 作用域的 crates.io API 令牌，并将其保存为 `crates-io` GitHub 环境中的 `CARGO_REGISTRY_TOKEN` 密钥。该环境可以要求审核者批准，使令牌仅在批准后使用。crates.io 允许突发发布五个全新 crate 名称，之后每十分钟允许一个；脚本遇到限流响应后会等待，任务的时间预算为 180 分钟。

`0.5.1` 是首次 crates.io 发布，使用旧的 `litematic-*` 库 crate 名称。`0.5.2` 以 `blockscope-*` 名称发布相同的库。`0.5.2` 发布成功后，撤回旧版本，使新的依赖解析使用新命名空间：

```bash
for crate in litematic-nbt litematic-scene litematic-core litematic-mesh \
  litematic-material litematic-render litematic-video; do
  cargo yank --version 0.5.1 "$crate"
done
```

`blockscope-cli` `0.5.1` 已位于新命名空间；不要撤回它。

每个 crate 都拥有首个版本后，可以用[可信发布](https://crates.io/docs/trusted-publishing/)替换长期令牌：在 crates.io 上配置仓库、`publish-crates.yml` 工作流和 `crates-io` 环境，然后通过 `rust-lang/crates-io-auth-action` 交换 OIDC 令牌。可信发布无法创建全新 crate，因此引导阶段仍然需要令牌。

要从干净的标签检出进行本地打包检查，请运行 `TAG=vX.Y.Z DRY_RUN=true bash .github/scripts/publish-crates.sh`；它会执行相同的预检，并列出每个 crate 的包内容，但不上传。

## 容量参考

`blockscope capacity` 还会报告 `suggestedMaxQuads`：可用内存的 80% 除以每个四边形约 400 字节。默认网格上限取 5,000,000 个四边形和该预算中的较小值，因此 1 GiB 容器会比 32 GiB 主机更早拒绝过大的投影文件。`--force-limits` 绕过此上限，只适合在内存充足的主机上处理可信输入。

| 机器 | 工作进程数 | 线程数 | 默认档位 | 每个工作进程的峰值 RSS |
| --- | --- | --- | --- | --- |
| 1 CPU / 1 GiB 容器 | 1 | 1 | 1024 @ ss1 | ~200 MB |
| 1 CPU / 2 GiB VPS | 1 | 1 | 1024 @ ss1 | ~200 MB |
| 2 CPU / 2 GiB 容器 | 1 | 2 | 1024 @ ss2 | ~250 MB |
| 4 CPU / 8 GiB | 2 | 2 | 2048 @ ss2 | ~350 MB |
| 12 CPU / 32 GiB | 4 | 3 | 2048 @ ss2 | ~350 MB |

这些值来自 `blockscope capacity` 中的公式；自动值不适合某次部署时，可通过 `--workers`、`--threads` 或 `--memory` 覆盖。
