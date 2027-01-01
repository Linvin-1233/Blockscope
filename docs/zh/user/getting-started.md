---
title: "安装与快速开始"
description: "安装发布版程序、渲染 PNG 并加载 Minecraft 贴图。"
---

渲染 PNG 需要 `.litematic` 文件和 [Blockscope 发布版程序](https://github.com/Linvin-1233/Blockscope/releases)，无需安装 Rust 或运行 Minecraft。导出 MP4 或 GIF 还需要 ffmpeg 4.4 或更新版本。

## 发布包

按文件名中的平台标识选择安装包。Windows MSI 会配置 `PATH`；ZIP 可免安装运行。

| 系统 | 文件名中的平台标识 | 格式 |
| --- | --- | --- |
| Windows 64 位 | `x86_64-pc-windows-msvc` | MSI 或 ZIP |
| macOS，Apple 芯片 | `aarch64-apple-darwin` | tar.gz |
| macOS，Intel 芯片 | `x86_64-apple-darwin` | tar.gz |
| Linux x86_64，只用 CPU | `x86_64-unknown-linux-musl` | tar.gz |
| Linux ARM64，只用 CPU | `aarch64-unknown-linux-musl` | tar.gz |
| Linux x86_64，需要 GPU | `x86_64-unknown-linux-gnu` | tar.gz |

Windows、macOS 和 Linux GNU 发布包包含 GPU 支持。Linux GNU 版需要 glibc 和 Vulkan 加载器；静态链接的 musl 版适用于仅使用 CPU 的 Linux 环境。

## 安装

以下命令下载 [v0.6.1](https://github.com/Linvin-1233/Blockscope/releases/tag/v0.6.1)，校验 SHA-256 后安装或解压。安装其他版本时，修改第一行的版本号。

<Tabs>
<Tab title="Windows · MSI">

在 PowerShell 中运行。安装程序仅为当前用户安装，无需管理员权限。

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

安装程序会把 `%LOCALAPPDATA%\Programs\Blockscope` 加入当前用户的 `PATH`。安装完成后，重新打开终端，运行 `blockscope --version`。

静默安装时，将最后一行改为 `msiexec /i $file /qn`。从“设置 → 应用”卸载时，系统会移除对应的 `PATH` 条目。

</Tab>
<Tab title="Windows · ZIP">

在 PowerShell 中运行：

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

ZIP 不会自动配置 `PATH`。在解压目录运行后续示例时，使用 `.\blockscope.exe` 代替 `blockscope`。

</Tab>
<Tab title="Linux">

此示例使用 x86_64 CPU 版。其他平台需将第二行的 `x86_64-unknown-linux-musl` 替换为表中对应的标识。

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

将解压目录加入 `PATH`，或在该目录使用 `./blockscope` 代替后续示例中的 `blockscope`。

</Tab>
<Tab title="macOS">

此示例使用 Apple 芯片版。Intel Mac 需将第二行的 `aarch64-apple-darwin` 替换为 `x86_64-apple-darwin`。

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

将解压目录加入 `PATH`，或在该目录使用 `./blockscope` 代替后续示例中的 `blockscope`。

</Tab>
</Tabs>

## 渲染 PNG
以下示例使用当前源码版，v0.6.1 需在投影路径前加 `render`。


将 `model.litematic` 替换为输入文件路径。路径含空格时，使用双引号，例如 `"我的小屋 2.litematic"`。

```sh
blockscope model.litematic
```

命令在当前目录生成 `model.png`。默认图片为 1024 × 1024 像素，背景透明。若文件已存在，依次尝试 `model-2.png`、`model-3.png`，保留已有文件。`-o preview.png` 指定名称并允许覆盖。可选 `--size 1080p` 或 `--size 4k`。

普通预览建议预留至少 1 GiB 内存。`--supersample`（`--ss`）可设为 1–4，默认 2。数值越高边缘越平滑，出图越慢，图片尺寸不变。`-q` 只输出保存路径，`--verbose` 显示详细统计。

## 加载原版贴图

默认自动查找本机客户端 jar，找不到时会提示并使用内置颜色。投影文件记录方块种类、位置等数据，不含贴图。将 `client.jar` 替换为与投影所用游戏版本相符的 Minecraft Java 版客户端 jar 路径：

```sh
blockscope model.litematic --client-jar client.jar --output textured.png
```

命令将带贴图的图片写入 `textured.png`。使用已解压的资源时，以 `--assets ./assets` 代替 `--client-jar client.jar`。自定义贴图的配置见[材质与资源包](/zh/user/materials)。

## 文件诊断

`validate` 检查文件能否读取，`inspect` 输出详细诊断：

```sh
blockscope validate model.litematic
blockscope inspect model.litematic --json
```

错误码及处理方法见[故障排查](/zh/user/troubleshooting)。

## 从源码构建

实体渲染、告示牌文字、分带输出和实验性 DDA 已包含在 [v0.6.1](/zh/user/features) 中，无需为这些功能构建源码。自行构建 CLI 时，使用 Rust 1.100 或更新的稳定版：

```sh
git clone https://github.com/Linvin-1233/Blockscope.git
cd Blockscope
cargo build --release -p blockscope-cli
```

程序输出路径为 `target/release/blockscope`，Windows 下为 `target/release/blockscope.exe`。如果 `PATH` 中同时存在发布版程序，使用此路径直接运行。

默认构建仅支持 CPU。离屏 GPU 后端需要硬件适配器、对应驱动及以下构建选项：

```sh
cargo build --release -p blockscope-cli --features gpu
```

运行时默认使用 `--backend auto`，不强制使用 GPU。工作区测试命令为 `cargo test --workspace`。

[命令参考](/zh/user/cli) · [English](/user/getting-started)
