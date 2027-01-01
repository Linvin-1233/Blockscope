---
title: "材质与资源包"
description: "加载原版贴图、应用自定义资源包并诊断模型或贴图缺失。"
---

`blockscope model.litematic` 在 Windows、macOS、Linux 的官方启动器、Prism Launcher、MultiMC、Modrinth App 和 CurseForge 常用目录查找客户端 jar。不会下载文件。优先原版，按 `version.json` 的 `world_version` 与投影数据版本匹配；没有完全匹配时选最接近的版本，距离相同时选较旧版本。版本不符时，警告会显示投影与所选客户端的游戏版本，只有无法识别时才显示数据版本数字。找不到时提示并使用内置颜色。

`--jar`（或 `--client-jar`）可指定单个文件或目录。指定 `--assets` 也会关闭自动查找。`--resource-pack` 仍覆盖基础资源。自动查找仅用于直接出图，服务与其他子命令仍需显式提供资源。

## 加载原版贴图

将 `client.jar` 替换为客户端 jar 路径。Blockscope 直接读取 jar，不会将其解压到当前目录。

```sh
blockscope model.litematic --client-jar client.jar --output vanilla.png
```

使用已解压的资源时，需要定位 `assets/minecraft/` 目录。例如，当前目录包含 `assets/minecraft/textures/` 时，运行：

```sh
blockscope model.litematic --assets ./assets --output vanilla.png
```

`--assets` 也接受包含 `assets/` 的目录。

## 应用自定义资源包

资源包可能只替换部分贴图。保留 `--client-jar` 可为资源包未包含的文件提供原版资源。

```sh
blockscope model.litematic --client-jar client.jar --resource-pack ./packs/my-pack.zip --output custom.png
```

`--resource-pack` 接受目录、ZIP 或 jar。资源包中的同名方块状态定义、模型和贴图优先于原版资源。默认的 `nearest` 采样保留像素边缘；`--texture-filter linear` 可对高清资源包进行插值采样。

## 诊断模型与贴图缺失

比较 `vanilla.png` 和 `custom.png` 可定位资源包覆盖造成的差异。如果只有自定义资源包的渲染结果异常，应检查被覆盖的文件。使用与渲染相同的资源参数生成 `materials` 报告：

```sh
blockscope materials model.litematic --client-jar client.jar --resource-pack ./packs/my-pack.zip --json
```

`entries` 中的字段分别描述模型来源和贴图状态：

- `pack-model` 表示找到资源包模型。`chest` 使用内置箱体、箱盖和锁扣模型。
- `fallback` 表示使用内置形状，不代表一定缺少贴图。例如，未定义几何元素的模型可提供 `particle` 贴图供内置形状使用。`textured` 表示是否使用了贴图。
- `unknown` 表示无法识别的方块，渲染为品红色。

`renderMaterials.missingPaths` 还会列出缺失的贴图路径。物品或文字缺失时，应检查 `renderReport` 诊断。完整的资源查找规则见[资源包材质](/zh/textures)。

客户端 jar 和资源包需要另行提供。仓库不分发 Minecraft 资产，使用时应遵守 Minecraft EULA 和资源包许可。

[命令参考](/zh/user/cli) · [限制与安全](/zh/user/limits) · [故障排查](/zh/user/troubleshooting) · [English](/user/materials)
