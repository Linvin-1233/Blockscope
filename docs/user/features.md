---
title: "Features and Limitations"
description: "Release capabilities, asset requirements, experimental backends, and GPU library sessions."
---

Blockscope reads `.litematic` versions 1–7 on Windows, Linux, and macOS. It renders saved data without running the game simulation. Redstone dust reflects its saved signal strength; circuits do not advance.

## Release binary capabilities

| Task | Command |
| --- | --- |
| Check the file, dimensions, regions, and diagnostics | `validate` for a summary, `inspect --json` for details and input and scene hashes |
| Count blocks | `stats` counts each block state separately, including different orientations |
| Preview a build or export a transparent PNG | `blockscope FILE` supports terminal previews, multiple orthographic views, lighting, and supersampling |
| Find missing textures | `materials` reports resource-pack coverage |
| Export a mesh | `mesh` writes OBJ or PLY. Choose PLY for vertex colors. Neither format embeds game textures. |
| Orbit a build | `animate` moves the camera between keyframes and uses ffmpeg 4.4 or later to encode MP4 or GIF |

See the [CLI reference](/user/cli) for examples. [Service mode](/user/service) handles repeated image and video requests. The separate [Cloudflare Workers adapter](/user/cloudflare-workers) is built and deployed from source, not shipped as a CLI release binary. It uses the CPU and returns a PNG by default, or a JSON report instead of an image.

## Asset requirements and visual differences

Schematics do not contain client assets. Without assets, the renderer uses built-in shapes and colors for common blocks, stairs, and fluids. A [client jar or resource pack](/user/materials) supplies models and textures for block states, including details such as chest lids, latches, and translucent glass.

Grass, leaves, and water use fixed plains colors rather than biome-specific tints. Animated textures use the first frame. Lighting options are `flat-v1` and `simple-ao-v1` with ambient occlusion. There are no real-time shadows, full light propagation, bloom, or mipmaps.

## v0.6.1 capabilities

- **Entities and text:** The renderer can draw supported mobs, armor stands, item frames, and text on standing and wall signs. The result depends on the saved data, models, textures, and fonts. The camera can move, but entity poses are static.
- **Experimental DDA:** Use CPU ray traversal for a single-view PNG. Only `--backend dda` enables it; `auto` never selects DDA. DDA can combine supported entities, items, and sign text with blocks, but scenes requiring replacement of base block geometry need CPU rasterization. See the [CLI restrictions](/user/cli#experimental-dda-rendering).
- **Automatic backend selection and memory budgets:** The default `--auto-policy existing` chooses CPU or GPU rasterization. Opt into `--auto-policy cost` for execution-path diagnostics and `--pixel-budget-mib` to select CPU bands when full-frame pixel buffers exceed the budget. Manual `--band-rows` also reduces single-view PNG pixel memory. The scene, mesh, textures, encoder, and temporary files remain outside that pixel budget. Historical DDA estimates do not affect backend selection or predict performance on the current host.
- **GPU 3D library sessions:** The `gpu` feature provides reusable rendering sessions, including `PageResidencySession`, with paged geometry residency for changing camera views. The repository's [diagnostic examples](/performance-interactive) measure complete frames without per-frame PNG encoding. These are library APIs and examples, not a `blockscope view` command or a released standalone desktop client; they require GPU-enabled source integration and usable hardware and drivers.

The service uses **protocol v6**. PNG jobs stream by default. Per-request content controls and `renderReport` carry over from v5. Check `hello.protocolVersion` and see the [migration details](/engine-protocol) before upgrading.

## GPU support and reproducibility

A GPU is optional. `blockscope FILE` defaults to `--backend auto`. Windows, macOS, and Linux GNU releases support offscreen GPU rendering. Linux musl and WebAssembly builds use only the CPU.

Pixels can differ across GPUs and drivers. For byte comparisons, keep the same build, inputs, and assets and use `--backend cpu --precision exact`.

[Limits and security](/user/limits) · [简体中文](/zh/user/features)
