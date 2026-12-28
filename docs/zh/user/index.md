---
title: "用户指南"
description: "安装、渲染、部署与故障排查指南。"
---

## 本地投影

| 任务 | 文档 |
| --- | --- |
| 安装程序并渲染 PNG | [安装与快速开始](/zh/user/getting-started) |
| 确认发布包与源码版对实体、告示牌文字的支持范围 | [功能与限制](/zh/user/features) |
| 加载原版贴图或自定义资源包 | [材质与资源包](/zh/user/materials) |
| 统计方块、调整视角、导出网格或视频 | [命令参考](/zh/user/cli) |
| 排查报错或画面异常 | [故障排查](/zh/user/troubleshooting) |

## 批量渲染

[服务模式](/zh/user/service)连续处理图片或视频任务。`serve` 启动一个工作进程，`supervise` 管理工作进程池。两者均可在 [Docker](/zh/user/docker) 中运行。

[Cloudflare Workers](/zh/user/cloudflare-workers)提供 HTTP PNG 渲染接口。接收上传文件的部署需要遵守[资源限制与安全边界](/zh/user/limits)。

[变更日志](https://github.com/Linvin-1233/Blockscope/blob/main/CHANGELOG.md) · [贡献指南](https://github.com/Linvin-1233/Blockscope/blob/main/CONTRIBUTING.md) · [行为准则](https://github.com/Linvin-1233/Blockscope/blob/main/CODE_OF_CONDUCT.md)
