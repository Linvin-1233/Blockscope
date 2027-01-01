---
title: "CLI Reference"
description: "Inspect schematics, adjust the camera, export images and video, and control memory use."
---

Replace `model.litematic` with your schematic path. Quote paths containing spaces. Use `blockscope -h` for common options, `blockscope --help` for all options and `blockscope help inspect` for a subcommand.

This page describes the current source build. Release v0.6.1 still requires `blockscope render model.litematic`.

## File validation and block counts

```sh
blockscope validate model.litematic
blockscope stats model.litematic
blockscope inspect model.litematic --json
```

- `validate` checks whether Blockscope can read the file and reports the version, region count, dimensions, and diagnostics.
- `stats` counts each block state separately. Different stair orientations, for example, appear on separate lines. `--json` provides machine-readable output.
- `inspect --json` prints the full manifest, including regions, bounds, statistics, diagnostics, `inputHash`, and `sceneHash`. `--compact` prints the JSON manifest on one line.

## Render a PNG

```sh
blockscope model.litematic
blockscope model.litematic --jar client.jar --size 4k -o textured.png
```

The default is `model.png` (1024 × 1024) in the current directory. If a file exists, Blockscope tries `model-2.png`, `model-3.png` and so on. Concurrent runs also preserve each other’s files. An explicit `-o` or `--output` replaces the target. Local client textures are selected automatically. `--jar` (also `--client-jar`) accepts a file or directory.

Each PNG gets one row with its actual path, dimensions and file size. The summary shows schematic dimensions, non-air blocks, entities and textures once per run. Block entities are counted separately. Peak resident memory appears where supported. File sizes and memory use decimal KB and MB.

`Time` shows total and phase times in milliseconds. `load` includes opening the schematic and textures, `prepare` covers scene setup, and `draw` includes geometry built during rendering. Single PNGs show save time separately. Multiple views, bands and DDA interleave drawing and saving, so they show `draw + save`. Missing models and textures produce a warning on standard error.

- `-q` / `--quiet`: print only saved paths to standard output, one per line. With `--no-file` no paths are printed.
- `--verbose`: show triangle counts, backend details and individual resource diagnostics. By default, repeated warnings such as unavailable skins or missing sign fonts are summarized on standard error.
- `--json`: keep structured statistics with the actual path in each saved image’s `output` field.

`--assets ./assets` loads extracted assets. `--resource-pack` accepts a directory, ZIP, or jar whose matching files override the base assets. Generate a [texture coverage report](/user/materials) with the same asset arguments:

```sh
blockscope materials model.litematic --client-jar client.jar --json
```

### Camera angles

The default camera views the build from the southwest at an elevation of 30°. `--yaw 0` selects a view from the south. `--views` accepts multiple yaw angles; the following example uses two angles 180° apart:

```sh
blockscope model.litematic --yaw 0 --elevation 30 --output south.png
blockscope model.litematic --views 45,225 --output view.png
```

The second command writes `view-45.png` and `view-225.png`, not `view.png`. Single-view output retains the specified filename. `--views` accepts up to 64 distinct angles. Values that parse to the same angle are duplicates.

Without `-o`, `--views 45,225` writes `model-yaw-45.png` and `model-yaw-225.png`. If either exists, the entire set advances to the next free number, such as `model-2-yaw-45.png` and `model-2-yaw-225.png`. The `yaw` label distinguishes angles from single-image numbers.

With a full mesh, Blockscope renders views in parallel batches within the `--threads` limit. It writes the results in input order and releases each batch before starting the next. GPU renders share one mesh upload across views.

### Image quality and background

```sh
blockscope model.litematic --size 8k --ss 4
blockscope model.litematic --width 2048 --height 2048 --supersample 2 --background "#F5F5F5" --output large.png
```

| Option | Effect |
| --- | --- |
| `--size` | `1080p` (1920×1080), `1440p` (2560×1440), `4k` (3840×2160), `8k` (7680×4320), a square edge such as `8192`, or `800x600`. Cannot be combined with `--width` or `--height`. |
| `--width`, `--height` | Each defaults to 1024 pixels and accepts 33–8192 for local stills. Check the [sample limit](/user/limits) before increasing both. |
| `--supersample`, `--ss` | 1–4, default 2. Higher values smooth edges and take longer. The output dimensions stay the same. |
| `--background` | PNGs default to `transparent`. Quote `"#RRGGBB"` or `"#RRGGBBAA"` so the shell doesn't treat `#` as a comment. |
| `--lighting` | The default, `simple-ao-v1`, darkens corners where blocks meet. Use `flat-v1` to disable ambient occlusion. |
| `--texture-filter` | The default, `nearest`, preserves pixel edges. `linear` interpolates between neighboring pixels. |
| `--sphere-fit` | Fit a bounding sphere to keep the camera scale steady as the build rotates in view. |

### Terminal preview

```sh
blockscope model.litematic -t --no-file
blockscope model.litematic -t --terminal-protocol kitty
```

`-t` enables terminal display. `--no-file` skips the PNG. The legacy aliases `preview` and `term` still work.

Blockscope fits the image to the terminal window unless you specify `--terminal-width` in columns or `--terminal-height` in rows. `--terminal-protocol` accepts `auto` (default), `kitty`, `iterm2`, `sixel`, or `halfblocks`.

In `tmux` or `screen`, automatic detection selects half blocks. If you enable graphics passthrough, you can select another protocol explicitly. Redirecting graphics to a log records escape sequences rather than a picture. With `--json`, Blockscope sends graphics to standard error and keeps standard output for JSON.

## Export OBJ or PLY

```sh
blockscope mesh model.litematic --obj out.obj
blockscope mesh model.litematic --ply out.ply
```

Choose PLY for vertex colors. Neither format includes game textures or materials. Use `blockscope FILE` for a textured image.

## Export MP4 or GIF

Run `ffmpeg -version` to check for ffmpeg 4.4 or later. If ffmpeg isn't on `PATH`, pass its executable path to `--ffmpeg`.

```sh
blockscope animate model.litematic --keyframe 0:45:30 --keyframe 6:405:30 --sphere-fit --output orbit.mp4
blockscope animate model.litematic --keyframe 0:45:30 --keyframe 4:405:30 --background transparent --output orbit.gif
```

Each `--keyframe` takes `TIME:YAW:ELEVATION` in seconds and degrees. The MP4 example moves the camera from 45° to 405° in six seconds, completing one full turn. Setting the final angle to 45° instead would produce no rotation.

MP4 uses H.264 and requires even dimensions and an opaque background. Videos default to black. GIF supports transparency, but each pixel must be either transparent or opaque.

| Option | Effect |
| --- | --- |
| `--output`, `--format` | The default filename is `animate.mp4`. The extension selects the format unless you specify `--format mp4` or `--format gif`. |
| `--keyframe` | Supply one per keyframe. Times must be nonnegative and strictly increasing. Use keyframes instead of `--yaw`, `--elevation`, or `--views`. |
| `--duration` | Defaults to the last keyframe time in seconds. A longer duration holds the final camera position. |
| `--fps` | Choose 1–60 frames per second. MP4 defaults to 30 and GIF to 15. |
| `--no-loop` | Disable looping and include one extra sample. At 30 fps, a six-second clip has 181 frames instead of 180. |
| `--easing` | `linear` (default) moves at constant speed between keyframes. `smooth` slows down near each keyframe. |
| `--quality` | Choose `low`, `medium` (default), or `high`. |
| `--json` | Print the video report. For GPU renders, `gpuStages` summarizes time per stage. |

By default, clips must fit both limits: 60 seconds and 1,800 frames. `animate` rejects `--stream-mesh`.

`--backend` selects the renderer for each frame. `--encoder` selects the MP4 encoder independently: CPU rendering can use GPU encoding, and GPU rendering can use software encoding.

The default, `--encoder auto`, probes hardware encoders at the output size and falls back to libx264. `software` forces libx264. An explicit `nvenc`, `qsv`, `amf`, `videotoolbox`, or `vaapi` request returns `ENCODER_UNAVAILABLE` if that encoder cannot handle the job.

## Entities and sign text

`blockscope FILE`, `mesh`, `animate`, `bench`, and `materials` include ordinary entities and block-entity details by default. `--no-entities` hides ordinary entities while preserving sign text.

| Option | Effect |
| --- | --- |
| `--no-entities` | Hide ordinary entities and their attachments. Keep sign text. |
| `--no-block-entity-details` | Hide details that depend on saved block-entity data, including sign text. Keep the base models. |
| `--ignore-block-entity-nbt` | Skip block-entity data while parsing. This removes sign text. Truncated lists are rejected. |

The first two flags act independently and set request defaults for `serve` and `supervise`. The versioned `renderReport` records the effective flags, bounds, statistics, diagnostics, and backend without including raw NBT or texture pixels.

## Memory controls

`blockscope capacity --json` reports available CPU and memory resources and recommends worker and thread counts. `blockscope bench model.litematic` measures parsing, meshing, rendering, and PNG encoding separately.

### Mesh memory

```sh
blockscope model.litematic --stream-mesh --threads 4 --output large.png
```

`--stream-mesh` builds and renders the mesh in batches. The default is `auto`; the bare flag means `on`. Choose `off` to retain the full mesh.

`mesh --greedy-mesh` merges compatible coplanar unit faces. `blockscope FILE` and `bench` accept the flag for compatibility and keep the original faces to preserve pixels. `--quantize-mesh` rounds fluid and plant vertices to a 1/1440-block grid to reduce memory use, but it can move edge pixels. Both options default to off.

`--threads 0` uses the available parallelism, up to 256 threads. Reduce the count per job when running several jobs at once.

Both the CLI and the service stream entities and sign text alongside block pages, and include overhanging models and outlying entities in the camera bounds. With `auto` or `on`, a render error never retries with a full mesh.

### Pixel buffer memory

```sh
blockscope model.litematic --backend cpu --band-rows 64 --output bands.png
```

`--band-rows 64` limits pixel buffers to 64 output rows plus their supersamples. The accepted range is 1 through the image height. CPU bands produce the same PNG bytes as full-frame output and preserve sign text, including legacy signs with only `Text2`, `Text3`, or `Text4`.

Smaller bands can increase disk I/O. Geometry may also need temporary storage. The encoder writes a temporary PNG beside the target and replaces the target only after it finishes writing.

`--band-rows` requires a single CPU or DDA view and a PNG file. It excludes terminal output, `--no-file`, and multiple views. `--stream-mesh` controls geometry separately.

Use `--force-limits` only for trusted files. Raising the [resource limits](/user/limits) can exhaust memory.

## Backend selection

The default, `--backend auto`, normally uses the CPU for small scenes. It selects the GPU only when a hardware adapter is available, the scene meets the precision requirements, estimated VRAM use stays within 60%, and the cost model predicts a speedup. Without GPU support, `auto` uses the CPU and an explicit `gpu` request fails with `BACKEND_UNAVAILABLE`.

For byte comparisons, keep the same build, input, and assets and use `--backend cpu --precision exact`. The default `exact` mode projects translucent faces in double precision when it can recover their compact local coordinates without loss. Other faces retain compact screen coordinates.

`--precision fast` saves memory by storing screen coordinates in single precision. It can change edge coverage and nearest-neighbor sampling. GPU backends ignore this setting, and their output may differ across drivers.

### Experimental DDA rendering

```sh
blockscope model.litematic --backend dda --output experimental.png --json
```

DDA traces rays on the CPU and combines blocks, entities, items, and sign text at each sample. It uses the same textures and fonts as CPU rasterization. Both paths use the same depth for coincident axis-aligned faces, but DDA sorts transparent surfaces by depth at each sample. Overlapping surfaces can differ in color between paths. Scenes that replace base block geometry return `DDA_REPLACEMENT_UNSUPPORTED` and require `--backend cpu`.

DDA writes one PNG in bands of 64 rows, or fewer if the image is shorter. Keep `--precision exact` and `--stream-mesh auto`. DDA rejects terminal output, greedy or quantized meshes, and explicit mesh streaming settings of `on` or `off`.

The JSON report includes the backend, band height, ray count, skipped sections, and peak memory. `supplementalGeometry` is true if the renderer produced at least one extra quad, even if hidden. An empty chest record alone leaves it false.

### Automatic selection

The default policy is `--auto-policy existing`. `--auto-policy cost` reports the render path and applies a pixel buffer budget. It requires `--backend auto`, a single PNG output, and no terminal options or `--band-rows`.

```sh
blockscope model.litematic --auto-policy cost --width 768 --height 768 --supersample 1 --threads 4 --output scene.png --json
blockscope model.litematic --auto-policy cost --width 1024 --height 1024 --supersample 1 --pixel-budget-mib 4 --output bands.png
```

The first command prints render statistics to standard output. On success, standard error includes a JSON record prefixed with `auto-decision `. `executed` names the actual path and the top-level `recommendation` matches it. `decisionUs` measures selection time in microseconds, not rendering time.

Diagnostic `schemaVersion: 2` places `cpuMs`, `ddaMs`, and `predictedSavingMs` under `dda.reference`, rather than directly under `dda`. These estimates describe the reference machine in a [historical benchmark](/performance); they do not predict runtime on the current host. The policy does not check the processor model. Only `--backend dda` runs DDA, regardless of `dda.reference.recommendation`.

The reference comparison applies to scenes similar to the benchmark's slab: roughly 2050 × 2562 blocks across and two blocks thick, with built-in colors, the default camera, four worker threads, and 1× sampling. Matching jobs report `dda.reason: "reference-only"`. Otherwise `dda.reference` is `null` and `dda.reason` identifies the mismatch.

The second command limits CPU raster pixel buffers to 4 MiB. At the specified dimensions and sampling rate, each band holds 128 rows. `--pixel-budget-mib` takes a positive integer and requires `--auto-policy cost`. The budget excludes the scene, mesh, textures, encoder, and temporary files.

If a full frame fits, the normal backend policy applies. Otherwise, the renderer uses CPU bands. If even one row exceeds the budget, the command fails without replacing the existing output.

## Terminal output and exit codes

Run `blockscope` without arguments for a brief help screen. Place `--color` before or after a command. The default, `auto`, colors terminal output unless you set `NO_COLOR`. `always` forces color and `never` disables it. JSON contains no color codes.

`blockscope FILE`, `bench`, `mesh`, and `materials` send progress to standard error. Progress stays off when standard error isn't a terminal, when you set `CI` or `NO_COLOR`, or when you pass `--json` or `--color never`.

Exit code `0` means success, `1` means an internal error, and `2` means invalid input, a parse failure, or a resource limit.

[Service mode](/user/service) · [Troubleshooting](/user/troubleshooting) · [简体中文](/zh/user/cli)
