---
title: "Docker"
description: "容器镜像构建、文件挂载、资源分配与渲染依赖。"
---

## 镜像构建与启动检查

在仓库根目录构建默认的 CPU 镜像。第二条命令启动工作进程并发送关闭请求，用于检查启动和退出行为。

```sh
docker build -t blockscope .
printf '%s\n' '{"type":"shutdown"}' | docker run --rm -i blockscope serve
```

容器以 `render` 用户（UID `10001`）运行，工作目录为 `/data`。镜像不含 Minecraft 资产。示例中的 `/host/client.jar` 和 `/host/jobs` 需替换为实际宿主机路径。

## 单个工作进程

```sh
docker run --rm -i \
  --cpus=2 --memory=2g \
  -v /host/client.jar:/assets/client.jar:ro \
  -v /host/jobs:/data \
  blockscope serve --client-jar /assets/client.jar
```

`-i` 保持标准输入开启。工作进程发送 `hello` 后，每行发送一条 [JSON 请求](/zh/user/service)。

请求路径必须使用容器内的绝对路径。例如，宿主机文件 `/host/jobs/model.litematic` 对应 `input.path` 的 `/data/model.litematic`。`outputDir` 设为 `/data/out` 时，图片写入宿主机的 `/host/jobs/out`。`render` 用户必须具有输入文件读取权限和输出目录写入权限。客户端 jar 应以只读方式挂载。

## 分配 CPU 和内存

`capacity` 输出指定容器配额下建议的进程数、线程数和分辨率：

```sh
docker run --rm --cpus=1 --memory=1g blockscope capacity --json
```

对于 1 个 CPU 和 1 GiB 内存，建议初始配置为单进程、单线程和较低分辨率。以下示例为容器分配 4 个 CPU 和 4 GiB 内存，并启动两个工作进程，每个进程使用两个线程：

```sh
docker run --rm -i \
  --cpus=4 --memory=4g \
  -v /host/client.jar:/assets/client.jar:ro \
  -v /host/jobs:/data \
  blockscope supervise --workers 2 --threads 2 --client-jar /assets/client.jar
```

## GPU 与视频依赖

GPU 支持需要使用构建参数 `--build-arg GPU=1`：

```sh
docker build --build-arg GPU=1 -t blockscope:gpu .
```

镜像不含显卡驱动。Linux 宿主机需安装驱动，并向容器开放 Vulkan 设备访问权限。对于 `/dev/dri` 下的设备，在镜像名前添加 `--device /dev/dri`，并使用镜像 `blockscope:gpu`。没有可用适配器时，`auto` 使用 CPU。不同驱动的输出像素可能不同。

导出 MP4 或 GIF 还需要容器内的 ffmpeg 4.4 或更新版本。默认镜像不含 ffmpeg。可以在派生镜像中安装，也可以挂载静态可执行文件。若程序不在 `PATH` 中，用 `--ffmpeg` 指定容器内的路径。

[部署说明](/zh/deployment) · [限制与安全](/zh/user/limits) · [English](/user/docker)
