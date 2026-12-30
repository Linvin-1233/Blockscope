# Windows 查看器：DXC 发布选择

建议先发布不含 DXC 的查看器，允许用户自行安装微软的编译器。需要随包提供时，先确认二进制分发权、用户条款与第三方声明。以下是工程核对记录，不能代替法律意见。

## 文件与体积

核对的是 [DirectXShaderCompiler v1.8.2505.1](https://github.com/microsoft/DirectXShaderCompiler/releases/tag/v1.8.2505.1) 的 [dxc_2025_07_14.zip](https://github.com/microsoft/DirectXShaderCompiler/releases/download/v1.8.2505.1/dxc_2025_07_14.zip)，共 26,505,604 字节。SHA-256 为 `9ad895a6b039e3a8f8c22a1009f866800b840a74b50db9218d13319e215ea8a4`。

| `bin/x64/` | 解压字节 | ZIP 中压缩字节 | 用途 |
| --- | ---: | ---: | --- |
| `dxc.exe` | 1,258,040 | 349,551 | 命令行工具，查看器不调用 |
| `dxcompiler.dll` | 17,837,088 | 7,865,959 | wgpu 动态加载，约 17.01 MiB |
| `dxil.dll` | 1,494,048 | 673,808 | 外部验证器；本次只提供编译器 DLL 也成功 |

该版 `ReleaseNotes.md` 说明从 1.8.2505 起编译器默认使用内部验证器。Windows RTX 3060 的 4K 离屏实测中，提供两个 DLL 时进程加载了两者；只提供 `dxcompiler.dll` 时未加载 `dxil.dll`，仍生成完整帧。若要兼容其他工具或版本，需按相应版本复测。

## 授权核对

压缩包根目录的 `ReleaseNotes.md` 将 `d3d12shader.h` 对应到 `LICENSE-MIT.txt`，其余文件对应到 `LICENSE-LLVM.txt`（University of Illinois/NCSA）。后者要求二进制分发时在随附文档或材料中重现版权、条件和免责声明，并限制使用相关名称背书。

同一包还附有 `LICENSE-MS.txt`，标题为 Microsoft DirectX Shader Compiler。其条款限 Windows 使用，分发授权引用可分发清单中的目标代码，要求应用提供实质主要功能、分销商和最终用户接受至少同等保护的条款，并包含赔偿义务及例外、商标、源码授权、声明保留和出口限制。发布说明的两行映射没有解释它与微软条款的适用关系。不能仅凭开源仓库的许可证或附上声明就认定 DLL 可随 MIT 项目自由再分发。正式捆绑前应确认具体 DLL 在许可清单内以及如何满足这些条件；保留三份原始许可证、发布说明和适用的第三方声明。

## 启动与回退

查看器示例使用可选 `viewer` feature，窗口库 [winit 0.30.12](https://github.com/rust-windowing/winit/blob/v0.30.12/LICENSE) 为 Apache-2.0。发布二进制时需附许可证并保留适用声明。Cargo 不下载或嵌入 DXC 二进制。

用户可将官方 `bin/x64` 解压到受信任的私人目录，在启动脚本内选择 DX12 并设置搜索路径：

```bat
@echo off
setlocal
set "BLOCKSCOPE_DRAG_DX12=1"
set "PATH=%~dp0dxc\bin\x64;%PATH%"
"%~dp0viewer.exe" "C:\models\scene.litematic" "C:\models\1.20.1.jar"
```

删除两行 `set` 即可恢复默认后端。不要修改系统 PATH，也不要从模型所在的不受信任目录加载 DLL。若确认有权随包发布，也可以将匹配架构的 DLL 放在程序目录。

项目使用 [wgpu 31.0.1 Auto](https://github.com/gfx-rs/wgpu/blob/v31.0.1/wgpu-types/src/backend.rs#L924-L951)，未启用 `static-dxc`。DX12 初始化时尝试加载 `dxcompiler.dll`，加载失败时使用 FXC (`d3dcompiler_47.dll`)。DLL 已加载但无法创建编译器时不能假设也会回到 FXC。显式优先 DX12 的设备初始化失败后，Blockscope 会重新尝试默认后端；若仍不可用，查看器报错退出。Vulkan 和 Metal 不依赖 DXC。详见 [DX12 初始化](https://github.com/gfx-rs/wgpu/blob/v31.0.1/wgpu-hal/src/dx12/instance.rs#L36-L95) 与 [编译器加载](https://github.com/gfx-rs/wgpu/blob/v31.0.1/wgpu-hal/src/dx12/shader_compilation.rs)。

在同一台 RTX 3060 上，`viewer.exe --offscreen` 的独立进程从启动到退出各测一次：默认 4.828 秒、优先 DX12 且无私有 DXC 3.594 秒、优先 DX12 加私有 DXC 1.250 秒。三者均为 3840×2160、完整模型、零缺页。另一次模块采样确认缺失 DXC 时载入了 FXC 和 D3D12。这些时间包括进程退出和清理，与首个 GPU 帧完成时间口径不同。
