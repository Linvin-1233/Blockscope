# Blockscope

[![CI](https://github.com/Linvin-1233/Blockscope/actions/workflows/ci.yml/badge.svg)](https://github.com/Linvin-1233/Blockscope/actions/workflows/ci.yml) · [English](README.en.md)

Blockscope 是用 Rust 编写的 Minecraft 投影渲染器。它直接读取 Litematica 的 `.litematic` 文件，生成 PNG 预览图，也能沿指定的相机轨迹导出 MP4 或 GIF。整个过程不需要启动游戏，也不需要图形桌面。

如果你在维护一个投影站，可以在用户上传文件后自动生成缩略图，给同一座建筑拍几个角度，再统计每种方块的用量。单个文件可以直接用命令行处理。批量处理时，后端可以让 `blockscope serve` 常驻，通过标准输入输出收发 JSON，复用已经加载的资源。`blockscope supervise` 则负责把任务分给多个渲染进程。

## 渲染效果

当前源码版可直接出图：

```sh
blockscope house.litematic
blockscope house.litematic --size 4k --jar client.jar -o view.png
blockscope house.litematic --size 4096 --ss 4
```

默认在当前目录生成 `house.png`（1024×1024），若文件已存在，依次尝试 `house-2.png`、`house-3.png`，保留已有文件。`-o` 指定路径并允许覆盖。自动选择本机版本最接近的原版客户端贴图，找不到时使用内置颜色。Blockscope 不附带或下载游戏资源。`blockscope -h` 查看常用参数。v0.6.1 仍需在文件名前加 `render`。

默认显示图片大小、投影统计、材质、耗时和可用的峰值内存数据。`-q` 只列保存路径，`--verbose` 显示细节。`--supersample`（`--ss`）可选 1–4，默认 2；数值越大，边缘越平滑，耗时越长，图片尺寸不变。

画面取自投影保存时的状态。相机可以绕着建筑移动，但红石电路不会运行，水也不会继续流动。导出 MP4 或 GIF 需要另装 ffmpeg 4.4 或更新版本。

[当前发布版 v0.6.1](https://github.com/Linvin-1233/Blockscope/releases/latest) 支持 Windows、Linux 和 macOS。本版提供实体与告示牌文字、显式选择的实验性 DDA 后端、自动选后端诊断与像素预算，以及启用 `gpu` feature 的 3D 渲染库会话与诊断示例（不是新的 CLI 查看器命令）。功能范围与限制见[中文文档](https://blockscope.linvin.net/zh/user/features)。

## 参与开发

提交前运行 `just check` 或 `cargo xtask check`。请勿提交 Minecraft 客户端、游戏资源、资源包或私有投影文件。详见[贡献指南](CONTRIBUTING.md)。

## 许可证

MIT
