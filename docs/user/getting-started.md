---
title: "Installation and Quick Start"
description: "Install prebuilt binaries or build from source, then render your first schematic."
---

## Requirements

- Windows x86_64, Linux x86_64 / aarch64, or macOS aarch64 / x86_64
- No Rust toolchain is needed when using prebuilt binaries
- Rust stable (edition 2024; Rust 1.85 or newer recommended) when building from source
- Optional: a Minecraft client jar, an extracted `assets/` directory, or a resource pack
- Optional: ffmpeg 4.4 or newer on `PATH` for MP4/GIF export
- Optional: Docker
- At least 1 GiB of memory is recommended for a regular 1024x1024 preview. Supersampling, larger images, or huge structures need more.

## Download prebuilt binaries (recommended)

Download the installer or archive for your platform from [Releases](https://github.com/Linvin-1233/Blockscope/releases):

| Platform              | Target triple                | Format          |
| --------------------- | ---------------------------- | --------------- |
| Linux x86_64 (musl)   | `x86_64-unknown-linux-musl`  | `.tar.gz`       |
| Linux aarch64 (musl)  | `aarch64-unknown-linux-musl` | `.tar.gz`       |
| Linux x86_64 (glibc)  | `x86_64-unknown-linux-gnu`   | `.tar.gz`       |
| Windows x86_64        | `x86_64-pc-windows-msvc`     | `.msi` / `.zip` |
| macOS aarch64         | `aarch64-apple-darwin`       | `.tar.gz`       |
| macOS x86_64          | `x86_64-apple-darwin`        | `.tar.gz`       |

Names look like `blockscope-v0.5.0-x86_64-unknown-linux-musl.tar.gz`, and each file has a `.sha256` next to it with the extension removed (`blockscope-v0.5.0-x86_64-unknown-linux-musl.sha256`). Linux musl artifacts are linked statically against musl, the Linux GNU artifact requires glibc and the platform Vulkan loader, and the Windows artifact uses the static CRT. Windows, macOS, and Linux GNU archives enable the optional GPU feature; Linux musl archives are CPU-only.

### Linux

```bash
curl -LO https://github.com/Linvin-1233/Blockscope/releases/download/v0.5.0/blockscope-v0.5.0-x86_64-unknown-linux-musl.tar.gz
curl -LO https://github.com/Linvin-1233/Blockscope/releases/download/v0.5.0/blockscope-v0.5.0-x86_64-unknown-linux-musl.sha256
sha256sum -c blockscope-v0.5.0-x86_64-unknown-linux-musl.sha256
tar -xzf blockscope-v0.5.0-x86_64-unknown-linux-musl.tar.gz
./blockscope-v0.5.0-x86_64-unknown-linux-musl/blockscope --version
```

For the GPU-enabled glibc archive, use the same commands with `x86_64-unknown-linux-gnu` in place of `x86_64-unknown-linux-musl`.

### macOS

Use `aarch64-apple-darwin` for Apple Silicon (M-series) or `x86_64-apple-darwin` for Intel Macs:

```bash
curl -LO https://github.com/Linvin-1233/Blockscope/releases/download/v0.5.0/blockscope-v0.5.0-aarch64-apple-darwin.tar.gz
curl -LO https://github.com/Linvin-1233/Blockscope/releases/download/v0.5.0/blockscope-v0.5.0-aarch64-apple-darwin.sha256
shasum -a 256 -c blockscope-v0.5.0-aarch64-apple-darwin.sha256
tar -xzf blockscope-v0.5.0-aarch64-apple-darwin.tar.gz
./blockscope-v0.5.0-aarch64-apple-darwin/blockscope --version
```

### Windows: MSI installer (recommended)

Installs per user, so no administrator rights are required:

```powershell
$tag = "v0.5.0"
$name = "blockscope-$tag-x86_64-pc-windows-msvc"
Invoke-WebRequest "https://github.com/Linvin-1233/Blockscope/releases/download/$tag/$name.msi" -OutFile "$name.msi"
Invoke-WebRequest "https://github.com/Linvin-1233/Blockscope/releases/download/$tag/$name.msi.sha256" -OutFile "$name.msi.sha256"
Get-FileHash "$name.msi" -Algorithm SHA256
Get-Content "$name.msi.sha256"
msiexec /i "$name.msi"
```

It installs to `%LOCALAPPDATA%\Programs\Blockscope` and appends that directory to the current user's `PATH`; open a new terminal and `blockscope --version` works. Uninstall from Settings > Apps, which also removes the `PATH` entry. Use `msiexec /i "$name.msi" /qn` for a silent install.

### Windows: portable zip

Unpack it instead if you do not want an installed copy:

```powershell
$tag = "v0.5.0"
$name = "blockscope-$tag-x86_64-pc-windows-msvc"
Invoke-WebRequest "https://github.com/Linvin-1233/Blockscope/releases/download/$tag/$name.zip" -OutFile "$name.zip"
Invoke-WebRequest "https://github.com/Linvin-1233/Blockscope/releases/download/$tag/$name.sha256" -OutFile "$name.sha256"
Get-FileHash "$name.zip" -Algorithm SHA256
Get-Content "$name.sha256"
Expand-Archive "$name.zip" -DestinationPath .
.\$name\blockscope.exe --version
```

The hash printed by `Get-FileHash` must match the one in the `.sha256` file. Add the extracted directory to `PATH`; the examples below use `blockscope` for that executable.

## Build from source

Use this for development or when you need to modify the engine:

```bash
git clone https://github.com/Linvin-1233/Blockscope.git
cd Blockscope
cargo build --release -p blockscope-cli
```

Artifacts:

- Linux: `target/release/blockscope`
- Windows: `target/release/blockscope.exe`
- macOS: `target/release/blockscope`

Add `target/release` to `PATH` or use the full path.

The default source build is CPU-only. To add the optional offscreen GPU
rasterizer (requires a hardware adapter and platform GPU drivers):

```bash
cargo build --release -p blockscope-cli --features gpu
```

The resulting binary defaults to `--backend auto`, which uses the GPU only when
the policy predicts a win; `--backend cpu` is the byte-exact override. Windows,
macOS, and Linux GNU release archives enable this feature. Static Linux musl
release binaries are built without it because they cannot load the Vulkan
loader at runtime.

## Test

```bash
cargo test --workspace
```

## First Render

The built-in color catalog works without a resource pack:

```bash
blockscope inspect model.litematic --json
blockscope validate model.litematic
blockscope render model.litematic --output out.png
```

Use a Minecraft client jar for real materials:

```powershell
blockscope render model.litematic `
  --output out.png `
  --client-jar "C:\path\to\client.jar"
```

```bash
blockscope render model.litematic \
  --output out.png \
  --client-jar /path/to/client.jar
```

You can also point at an extracted assets directory:

```bash
blockscope render model.litematic --output out.png --assets /path/to/assets
```

## Next

- [CLI Reference](/user/cli)
- [Materials and Resource Packs](/user/materials)
- [Troubleshooting](/user/troubleshooting)
- [中文](/zh/user/getting-started)
