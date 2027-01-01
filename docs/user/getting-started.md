---
title: "Installation and Quick Start"
description: "Install a release binary, render a PNG, and load Minecraft textures."
---

PNG rendering requires a `.litematic` file and a [release binary](https://github.com/Linvin-1233/Blockscope/releases). Rust and a running Minecraft instance are not required. MP4 and GIF export additionally require ffmpeg 4.4 or later.

## Release packages

Select a package by the platform identifier in its filename. On Windows, the MSI configures `PATH`; the ZIP runs without installation.

| System | Platform identifier | Format |
| --- | --- | --- |
| Windows x86_64 | `x86_64-pc-windows-msvc` | MSI or ZIP |
| macOS, Apple Silicon | `aarch64-apple-darwin` | tar.gz |
| macOS, Intel | `x86_64-apple-darwin` | tar.gz |
| Linux x86_64, CPU only | `x86_64-unknown-linux-musl` | tar.gz |
| Linux ARM64, CPU only | `aarch64-unknown-linux-musl` | tar.gz |
| Linux x86_64 with GPU support | `x86_64-unknown-linux-gnu` | tar.gz |

Windows, macOS, and Linux GNU binaries include GPU support. The GNU build requires glibc and the Vulkan loader. Statically linked musl builds support CPU-only Linux hosts.

## Install

The following commands download [v0.6.1](https://github.com/Linvin-1233/Blockscope/releases/tag/v0.6.1) and verify the SHA-256 checksum before installation or extraction. To install another release, change the tag on the first line.

<Tabs>
<Tab title="Windows · MSI">

Run in PowerShell. The installer installs for the current user without administrator privileges.

```powershell
$tag = "v0.6.1"
$name = "blockscope-$tag-x86_64-pc-windows-msvc"
$url = "https://github.com/Linvin-1233/Blockscope/releases/download/$tag"
$file = "$name.msi"
$check = "$file.sha256"
Invoke-WebRequest "$url/$file" -OutFile $file -ErrorAction Stop
Invoke-WebRequest "$url/$check" -OutFile $check -ErrorAction Stop
if ((Get-FileHash $file -Algorithm SHA256).Hash -ne ((Get-Content $check -Raw) -split '\s+')[0]) {
    throw "SHA-256 mismatch: $file"
}
msiexec /i $file
```

The installer adds `%LOCALAPPDATA%\Programs\Blockscope` to your user `PATH`. Open a new terminal and run `blockscope --version`.

For a silent install, use `msiexec /i $file /qn` on the last line. Uninstalling from Settings → Apps removes the path entry.

</Tab>
<Tab title="Windows · ZIP">

Run in PowerShell:

```powershell
$tag = "v0.6.1"
$name = "blockscope-$tag-x86_64-pc-windows-msvc"
$url = "https://github.com/Linvin-1233/Blockscope/releases/download/$tag"
$file = "$name.zip"
$check = "$name.sha256"
Invoke-WebRequest "$url/$file" -OutFile $file -ErrorAction Stop
Invoke-WebRequest "$url/$check" -OutFile $check -ErrorAction Stop
if ((Get-FileHash $file -Algorithm SHA256).Hash -ne ((Get-Content $check -Raw) -split '\s+')[0]) {
    throw "SHA-256 mismatch: $file"
}
Expand-Archive $file -DestinationPath . -ErrorAction Stop
& ".\$name\blockscope.exe" --version
```

The ZIP does not change `PATH`. From the extracted directory, use `.\blockscope.exe` instead of `blockscope` in the following examples.

</Tab>
<Tab title="Linux">

This example uses the x86_64 CPU build. For another target, replace `x86_64-unknown-linux-musl` on the second line with the identifier from the table.

```bash
tag=v0.6.1
name="blockscope-$tag-x86_64-unknown-linux-musl"
url="https://github.com/Linvin-1233/Blockscope/releases/download/$tag"
curl -fLO "$url/$name.tar.gz" &&
  curl -fLO "$url/$name.sha256" &&
  sha256sum -c "$name.sha256" &&
  tar -xzf "$name.tar.gz" &&
  "./$name/blockscope" --version
```

Add the extracted directory to `PATH` or run `./blockscope` from that directory.

</Tab>
<Tab title="macOS">

This example uses Apple Silicon. On Intel Macs, replace `aarch64-apple-darwin` on the second line with `x86_64-apple-darwin`.

```bash
tag=v0.6.1
name="blockscope-$tag-aarch64-apple-darwin"
url="https://github.com/Linvin-1233/Blockscope/releases/download/$tag"
curl -fLO "$url/$name.tar.gz" &&
  curl -fLO "$url/$name.sha256" &&
  shasum -a 256 -c "$name.sha256" &&
  tar -xzf "$name.tar.gz" &&
  "./$name/blockscope" --version
```

Add the extracted directory to `PATH` or run `./blockscope` from that directory.

</Tab>
</Tabs>

## Render a PNG
These examples use the current source build. On v0.6.1 insert `render` before the schematic path.


Replace `model.litematic` with the input file path. Quote paths containing spaces, such as `"My House 2.litematic"`.

```sh
blockscope model.litematic
```

The command writes `model.png` in the current directory. The default image measures 1024 × 1024 pixels and has a transparent background. If it exists, Blockscope tries `model-2.png`, `model-3.png` and so on, leaving earlier files intact. Use `-o preview.png` to name or replace a file. Try `--size 1080p` or `--size 4k` for a wider image.

Reserve at least 1 GiB of memory for a typical preview. Set `--supersample` (`--ss`) to 1–4, default 2. Higher values give smoother edges and take longer without changing the image dimensions. Use `-q` for saved paths only or `--verbose` for detailed statistics.

## Load vanilla textures

Blockscope looks for a local client jar and warns before falling back to built-in colors. The schematic records block types and positions, not textures. Replace `client.jar` with the path to a Minecraft Java Edition client jar that matches the schematic's game version:

```sh
blockscope model.litematic --client-jar client.jar --output textured.png
```

The command writes the textured image to `textured.png`. For extracted assets, replace `--client-jar client.jar` with `--assets ./assets`. Custom textures are covered in [materials and resource packs](/user/materials).

## File diagnostics

`validate` checks whether Blockscope can read the file; `inspect` reports detailed diagnostics:

```sh
blockscope validate model.litematic
blockscope inspect model.litematic --json
```

Error codes and corrective actions are listed in [troubleshooting](/user/troubleshooting).

## Build from source

Entity rendering, sign text, banded output, and experimental DDA are included in [v0.6.1](/user/features); they do not require a source build. To build the CLI yourself, use stable Rust 1.100 or later:

```sh
git clone https://github.com/Linvin-1233/Blockscope.git
cd Blockscope
cargo build --release -p blockscope-cli
```

The binary is written to `target/release/blockscope` (`target/release/blockscope.exe` on Windows). Run this path directly when a release binary is also on `PATH`.

The default build is CPU-only. The offscreen GPU backend requires a hardware adapter, drivers, and the following build option:

```sh
cargo build --release -p blockscope-cli --features gpu
```

The default `--backend auto` selects a backend at runtime. It does not force GPU use. To run the workspace tests, use `cargo test --workspace`.

[CLI reference](/user/cli) · [简体中文](/zh/user/getting-started)
