---
title: "部署与资源预算"
description: "构建能力、容器配额、进程内存预算、视频设备与发布流程。"
---

生成 PNG 仅需要 `blockscope` 可执行文件。游戏纹理需要客户端 jar 或资源包，MP4 和 GIF 输出需要 ffmpeg。渲染进程必须具有这些文件的读取权限。

## 各构建的 GPU 支持

| 构建 | GPU 支持 |
| --- | --- |
| Windows x64 安装包和 ZIP | D3D12、Vulkan |
| macOS arm64、x64 发布包 | Metal |
| Linux x86_64 GNU 发布包 | Vulkan |
| Linux x86_64、aarch64 musl 发布包 | 仅 CPU |
| 默认 Cargo 构建、默认 Docker 镜像、Cloudflare Worker | 仅 CPU |

原生 GPU 构建命令为 `cargo build --release --locked -p blockscope-cli --features gpu`，容器构建命令为 `docker build --build-arg GPU=1 -t blockscope:gpu .`。运行时仍需要驱动和设备访问权限。驱动可用不保证 `auto` 选择 GPU，规则见[后端选择](/zh/backend-selection)。

Docker 镜像以 UID `10001` 运行，工作目录为 `/data`，默认启动 `serve`。资源应只读挂载，输出目录应单独授予写权限。请求使用容器内的绝对路径，挂载示例见 [Docker](/zh/user/docker)。[Cloudflare Worker](/zh/user/cloudflare-workers) 是独立的 Wasm 构建，通过 HTTP 处理请求，不启动 `serve`。

## 运行配额下的容量

`blockscope capacity --json` 报告进程运行环境内的容量。以下配置将容器限制为 1 个 CPU、1 GiB 内存，可与宿主机的检测结果比较：

```sh
docker build -t blockscope .
docker run --rm --cpus=1 --memory=1g blockscope capacity --json
```

`cores` 是进程可用的并行度，不是物理核心数。Linux 上，`cpuQuotaMilli` 为 `1000` 表示一核的时间配额；`null` 表示没有限额或无法读取。`memoryLimitBytes` 表示内存上限，`memoryAvailableBytes` 表示检测时还可用的内存。两者都不含显存。Linux 优先读 cgroup 限额和用量，未设内存限额时读 `/proc/meminfo`。

### 建议值与实际限制

`supervise` 默认采用 `suggestedWorkers` 和 `suggestedThreads`。工作进程数按可用线程数的一半向下取整，限制在 1–4，再根据内存预算下调。覆盖 `--workers` 时应同时指定 `--threads`；工作进程数变化不会重新计算线程建议。

`defaultWidth`、`defaultHeight` 和 `defaultSupersample` 是建议值，不是请求默认值。可用并行度为 1 时，建议尺寸为 1024 × 1024、1 倍采样；PNG 请求省略这些字段时，仍使用 1024 × 1024、2 倍采样。请求必须显式指定 `"supersample": 1` 才能降低采样成本。

| 限制 | 作用范围 | 默认取值 |
| --- | --- | --- |
| `supervise --memory` | 每个子进程的常驻内存，单位 MiB | 可用内存均分后取约 85%，至少 256 MiB。可用量未知时不推算上限 |
| `--cache-bytes` | 每个进程的场景和网格缓存估值，单位字节 | 独立 `serve` 取可用内存的一半；有监督进程上限时取该上限的一半 |
| `suggestedMaxQuads` | 单任务四边形数建议 | 按可用内存的 80%、每个四边形 400 字节估算，至少 100 万。可用量未知或为零时取 500 万 |

默认网格上限取 `suggestedMaxQuads` 与 500 万中的较小值。缓存预算用于淘汰条目，单个大场景仍可能保留。监督进程采样常驻内存，不能替代操作系统的硬限制。外部上传应保留[输入和输出限制](/zh/user/limits)；基准测试中的 `--force-limits` 不适用于不可信输入。

### 连续生成 PNG 时如何选择 CPU 线程池

一次只提交一个请求、希望降低延迟时，可先用 `serve --threads 0`。
在 Ryzen 9 9900X（12 核、24 硬件线程）上处理并发上传时，可先试
`supervise --workers 4 --threads 6`。每个工作进程会在任务之间保留
启动时配置的 CPU 线程池。PNG 请求另设 `threads` 时可能会创建临时线程池。

使用 1.20.1 客户端 jar 和 2 倍采样，4 个 `serve` 进程各用 6 个线程，
完成 600 个请求的吞吐量为 1024² 每秒 133 张、3840×2160 每秒 37 张。
改为 6 个进程各用 4 个线程后，吞吐量分别为每秒 148 和 38 张，
但延迟中位数分别从 20 增至 28 毫秒、从 88 增至 132 毫秒。
测试循环使用 60 份投影，不含管理器排队时间。请用实际上传的大小分布测量；
批次末尾如果只剩少数耗时较长的请求，其他进程就会空闲。

## 渲染与编码设备

`--backend` 选择帧渲染后端，`--encoder` 选择视频编码器，两者独立，CPU 渲染也可使用硬件编码。ffmpeg 4.4 或更新版本须位于 `PATH`，或通过 `animate`、`serve`、`supervise` 的 `--ffmpeg` 指定。发布包和默认镜像不包含 ffmpeg。

MP4 的 `--encoder auto` 按输出尺寸试编码一帧。macOS 优先探测 VideoToolbox，其他平台优先探测 NVENC。没有硬件编码器通过时，使用 `libx264`；显式指定的硬件编码器探测失败则返回错误。GIF 只接受 `auto` 和 `software`。

Linux 上的 VAAPI 探测与编码固定访问 `/dev/dri/renderD128`，不跟随渲染器的 GPU 选择。多卡主机须核对节点对应的设备及运行用户的访问权限；容器可将目标设备映射到该路径。`--encoder software` 禁用硬件编码。`BLOCKSCOPE_GPU_VRAM_BYTES` 仅调整显存估值，不改变编码设备。

## 维护者验证与发布流程

`just check` 执行格式检查、Clippy 和工作区测试。`just check-gpu` 执行启用 GPU 支持的 Clippy 检查，不测试硬件渲染。`just test-gpu` 应在实际适配器上运行，并核对是否有测试因缺少适配器而跳过。`gpu-tests.yml` 使用自托管 GPU 运行器。常规 CI 还检查 Wasm、容器协议和 Windows 安装与卸载。

1. 在 `CHANGELOG.md` 和 `CHANGELOG.en.md` 的 `[Unreleased]` 下填写发布说明。在工作区干净的 `main` 上运行 `just bump patch`、`minor` 或 `major`。命令会更新版本和锁文件、提交改动并创建附注标签，不会推送。
2. 用实际标签替换 `vX.Y.Z`，执行 `git push origin main vX.Y.Z`。`release.yml` 核对版本后创建 GitHub Release，上传六个平台归档、Windows MSI 和校验和。手动运行该工作流只试打包，不发布 MSI。下载示例指向已发布版本，新包可用后再更新。
3. `publish-crates.yml` 单独发布 Rust 包。它要求远程标签与检出提交一致、提交在 `origin/main` 历史中、版本匹配且检查通过。`crates-io` 环境提供 `CARGO_REGISTRY_TOKEN`，首次发布新包名需要 `publish-new`，后续版本需要 `publish-update`。手动触发时要显式选 `dry_run` 才不会上传。

本地打包验证命令为 `TAG=vX.Y.Z DRY_RUN=true bash .github/scripts/publish-crates.sh`，须在工作区干净的标签检出目录执行。脚本按依赖顺序处理显式清单中的包，跳过已发布版本。可发布的工作区成员须列入清单，私有成员须设置 `publish = false`。
