---
title: "Deployment and resource budgets"
description: "Build capabilities, container quotas, process memory budgets, video devices, and release procedures."
---

PNG generation requires only the `blockscope` executable. Game textures require a client jar or resource pack; MP4 and GIF output require ffmpeg. These files must be readable by the rendering process.

## GPU support by build

| Build | GPU support |
| --- | --- |
| Windows x64 installer and ZIP | D3D12, Vulkan |
| macOS arm64 and x64 releases | Metal |
| Linux x86_64 GNU release | Vulkan |
| Linux x86_64 and aarch64 musl releases | CPU only |
| Default Cargo build, default Docker image, Cloudflare Worker | CPU only |

For a native GPU build, run `cargo build --release --locked -p blockscope-cli --features gpu`. For a container, run `docker build --build-arg GPU=1 -t blockscope:gpu .`. The process still needs drivers and access to the device. Even with a working driver, [automatic selection](/backend-selection) can choose the CPU.

The Docker image runs as UID `10001` in `/data` and starts `serve` by default. Mount assets read-only and grant write access to a separate output directory. Requests use absolute paths inside the container. See [Docker](/user/docker) for mounts. The [Cloudflare Worker](/user/cloudflare-workers) is a separate Wasm build that handles HTTP requests without `serve`.

## Capacity under runtime quotas

`blockscope capacity --json` reports capacity within the process's runtime environment. The following container configuration limits the process to one CPU and 1 GiB of memory for comparison with the host:

```sh
docker build -t blockscope .
docker run --rm --cpus=1 --memory=1g blockscope capacity --json
```

`cores` measures parallelism available to the process, not physical cores. On Linux, `cpuQuotaMilli: 1000` means one CPU's worth of time. A `null` quota is unlimited or unknown. `memoryLimitBytes` is the memory ceiling; `memoryAvailableBytes` is the amount available at detection time. Neither includes VRAM. Linux checks cgroup limits and usage first, then reads `/proc/meminfo` when there is no memory limit.

### Recommendations and enforced limits

`supervise` defaults to `suggestedWorkers` and `suggestedThreads`. It starts with one worker per two available threads, rounds down, clamps the count to one through four, then reduces it to fit memory. When overriding `--workers`, set `--threads` too. Changing the worker count does not recalculate the thread recommendation.

`defaultWidth`, `defaultHeight`, and `defaultSupersample` are suggestions. For one available thread, the suggested size is 1024 × 1024 at 1×. A PNG request that omits those fields still renders at 1024 × 1024 with 2× supersampling. Send `"supersample": 1` to lower the sampling cost.

| Setting | Scope | Default calculation |
| --- | --- | --- |
| `supervise --memory` | Resident memory per worker in MiB | About 85% of an equal share of available memory, at least 256 MiB. No automatic ceiling if availability is unknown |
| `--cache-bytes` | Estimated scene and mesh cache bytes per worker | Half the available memory for standalone `serve`, or half the worker ceiling when the supervisor has one |
| `suggestedMaxQuads` | Suggested quad count per job | 80% of available memory at 400 bytes per quad, at least one million. Five million if availability is unknown or zero |

The default mesh cap is the lower of `suggestedMaxQuads` and five million. The cache budget guides eviction; a single large entry may remain. The supervisor samples process memory and cannot replace an OS memory limit. Keep [input and output limits](/user/limits) for uploads rather than copying `--force-limits` from benchmarks.

### Choosing a CPU pool for consecutive PNGs

For the lowest latency with one request at a time, start with `serve --threads 0`.
For concurrent uploads, try `supervise --workers 4 --threads 6` on a Ryzen 9
9900X (12 cores, 24 hardware threads). Each worker keeps its configured CPU
pool available between jobs. A different `threads` value on a PNG request
can create a temporary pool.

With a 1.20.1 client jar and 2× sampling, four `serve` processes with six
threads each finished 600 requests at 133 images/s at 1024² and 37 images/s
at 3840×2160. Six processes with four threads reached 148 and 38 images/s,
but median latency rose from 20 to 28 ms and from 88 to 132 ms respectively.
These runs cycled through 60 schematics and excluded supervisor queue time.
Measure your own mix, including large inputs: a few slow jobs can leave
other workers idle near the end of a batch.

## Rendering and encoding devices

`--backend` draws frames; `--encoder` compresses video. A CPU render can use hardware encoding. Put ffmpeg 4.4 or newer on `PATH` or pass `--ffmpeg` when starting `animate`, `serve`, or `supervise`. Neither the release packages nor the default image include ffmpeg.

For MP4, `--encoder auto` tests one frame at the requested size. It tries VideoToolbox first on macOS and NVENC first elsewhere. If no hardware encoder passes, it uses `libx264`. An explicit hardware choice fails if its probe fails. GIF accepts only `auto` and `software`.

On Linux, both the VAAPI probe and encoder use `/dev/dri/renderD128`. They do not follow the renderer's choice of GPU. On a multi-GPU host, check which device owns that node and whether the service user can access it. In a container, map the intended device to that path. Use `--encoder software` to avoid hardware encoding. Changing `BLOCKSCOPE_GPU_VRAM_BYTES` will not select an encoder device.

## Maintainer verification and release procedures

`just check` runs formatting checks, Clippy, and workspace tests. `just check-gpu` runs Clippy with GPU support, not a hardware test. Run `just test-gpu` on a real adapter and check for skipped tests. `gpu-tests.yml` targets a self-hosted GPU runner. Regular CI also checks Wasm, the container protocol, and Windows installation and removal.

1. Add notes under `[Unreleased]` in both `CHANGELOG.md` and `CHANGELOG.en.md`. On a clean `main`, run `just bump patch` (or use `minor` or `major`). It updates versions and the lockfile, commits the changes, and creates an annotated tag without pushing.
2. Substitute the actual tag in `git push origin main vX.Y.Z`. After checking the version, `release.yml` creates the GitHub Release and uploads six platform archives, the Windows MSI, and checksums. Manual dispatch tests packaging without publishing the MSI. Update download examples once the new files are available.
3. `publish-crates.yml` handles Rust packages separately. It checks the remote tag against the checkout, verifies that the commit is in the history of `origin/main`, checks the version, and runs the quality gate. The `crates-io` environment provides `CARGO_REGISTRY_TOKEN`. New names need `publish-new`; updates need `publish-update`. On manual dispatch, select `dry_run` explicitly to avoid uploading.

For a local packaging check, run `TAG=vX.Y.Z DRY_RUN=true bash .github/scripts/publish-crates.sh` from a clean checkout of the tag. The script processes an explicit list in dependency order and skips published versions. Add publishable workspace members to the list and mark private ones `publish = false`.
