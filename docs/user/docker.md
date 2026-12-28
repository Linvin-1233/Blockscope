---
title: "Docker"
description: "Container builds, filesystem mounts, resource allocation, and rendering dependencies."
---

## Image build and startup check

Build the default CPU image from the repository root. The second command starts a worker and sends a shutdown request to check startup and exit behavior.

```sh
docker build -t blockscope .
printf '%s\n' '{"type":"shutdown"}' | docker run --rm -i blockscope serve
```

The container runs as `render` (UID `10001`) in `/data`. The image contains no Minecraft assets. Replace `/host/client.jar` and `/host/jobs` with actual host paths.

## Single worker

```sh
docker run --rm -i \
  --cpus=2 --memory=2g \
  -v /host/client.jar:/assets/client.jar:ro \
  -v /host/jobs:/data \
  blockscope serve --client-jar /assets/client.jar
```

`-i` keeps standard input open. After the worker sends `hello`, send one [JSON request](/user/service) per line.

Use absolute paths inside the container. For example, if the host file is `/host/jobs/model.litematic`, set `input.path` to `/data/model.litematic`. Set `outputDir` to `/data/out` to write images to `/host/jobs/out` on the host. Give `render` permission to read the schematic and write to the output directory. Mount the client jar read-only.

## Allocate CPU and memory

`capacity` reports suggested worker counts, thread counts, and resolution for the configured container limits:

```sh
docker run --rm --cpus=1 --memory=1g blockscope capacity --json
```

For one CPU and 1 GiB of memory, the recommended starting configuration is one worker, one thread, and a lower resolution. The following example allocates four CPUs and 4 GiB of memory to two workers with two threads each:

```sh
docker run --rm -i \
  --cpus=4 --memory=4g \
  -v /host/client.jar:/assets/client.jar:ro \
  -v /host/jobs:/data \
  blockscope supervise --workers 2 --threads 2 --client-jar /assets/client.jar
```

## GPU and video dependencies

GPU support requires `--build-arg GPU=1`:

```sh
docker build --build-arg GPU=1 -t blockscope:gpu .
```

The image contains no GPU drivers. Linux hosts require installed drivers and container access to the Vulkan device. For devices under `/dev/dri`, add `--device /dev/dri` before the image name and use `blockscope:gpu` as the image. If no adapter is available, `auto` uses the CPU. Output pixels can vary across drivers.

MP4 and GIF export require ffmpeg 4.4 or later inside the container. The default image omits ffmpeg. Install it in a derived image or mount a static binary. If the binary isn't on `PATH`, pass its container path to `--ffmpeg`.

[Deployment](/deployment) · [Limits and security](/user/limits) · [简体中文](/zh/user/docker)
