---
title: "Features and Limitations"
description: "Supported schematic data, asset requirements, and differences between release binaries and source builds."
---

Blockscope reads `.litematic` versions 1–7 on Windows, Linux, and macOS. It renders saved data without running the game simulation. Redstone dust reflects its saved signal strength; circuits do not advance.

## Release binary capabilities

| Task | Command |
| --- | --- |
| Check the file, dimensions, regions, and diagnostics | `validate` for a summary, `inspect --json` for details and input and scene hashes |
| Count blocks | `stats` counts each block state separately, including different orientations |
| Preview a build or export a transparent PNG | `render` supports terminal previews, multiple orthographic views, lighting, and supersampling |
| Find missing textures | `materials` reports resource-pack coverage |
| Export a mesh | `mesh` writes OBJ or PLY. Choose PLY for vertex colors. Neither format embeds game textures. |
| Orbit a build | `animate` moves the camera between keyframes and uses ffmpeg 4.4 or later to encode MP4 or GIF |

See the [CLI reference](/user/cli) for examples. [Service mode](/user/service) handles repeated image and video requests. The separate [Cloudflare Workers endpoint](/user/cloudflare-workers) uses the CPU and returns a PNG by default. The source build can also return a JSON report instead of an image.

## Asset requirements and visual differences

Schematics do not contain client assets. Without assets, the renderer uses built-in shapes and colors for common blocks, stairs, and fluids. A [client jar or resource pack](/user/materials) supplies models and textures for block states, including details such as chest lids, latches, and translucent glass.

Grass, leaves, and water use fixed plains colors rather than biome-specific tints. Animated textures use the first frame. Lighting options are `flat-v1` and `simple-ao-v1` with ambient occlusion. There are no real-time shadows, full light propagation, bloom, or mipmaps.

## Source-build capabilities

The current workspace reports `0.5.2`, but the following features are absent from the v0.5.2 release binary. They require a [source build](/user/getting-started). Because the version strings match, use `blockscope render --help` to check option availability.

- **Entities and text:** The renderer can draw supported mobs, armor stands, item frames, and text on standing and wall signs. The result depends on the saved data, models, textures, and fonts. The camera can move, but entity poses are static.
- **Service protocol v5:** Choose entities and block-entity details per request and read `renderReport` in the result. The release uses v4. Check `hello.protocolVersion` when connecting.
- **Banded output:** Write a single-view PNG in row bands to reduce pixel buffer memory. The scene, mesh, and textures still require memory.
- **Experimental DDA:** Use CPU ray traversal for a single-view PNG. Only `--backend dda` enables it. The historical comparison in `--auto-policy cost` does not affect backend selection.

## GPU support and reproducibility

A GPU is optional. `render` defaults to `--backend auto`. Windows, macOS, and Linux GNU releases support offscreen GPU rendering. Linux musl and WebAssembly builds use only the CPU.

Pixels can differ across GPUs and drivers. For byte comparisons, keep the same build, inputs, and assets and use `--backend cpu --precision exact`.

[Limits and security](/user/limits) · [简体中文](/zh/user/features)
