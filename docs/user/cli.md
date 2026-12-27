---
title: "CLI Reference"
description: "Commands, rendering options, backend selection, terminal output, and exit codes."
---

See [Installation and Quick Start](/user/getting-started) for building `blockscope` and locating the binary.

## Commands

| Command     | Purpose                                                                                                     |
| ----------- | ----------------------------------------------------------------------------------------------------------- |
| `inspect`   | Print the stable manifest, including bounds, regions, statistics, diagnostics, `inputHash`, and `sceneHash` |
| `validate`  | Validate a file and print a summary                                                                         |
| `stats`     | Print block/material statistics                                                                             |
| `mesh`      | Build a mesh and optionally export OBJ or PLY                                                               |
| `render`    | Render PNG output or display directly in the terminal                                                       |
| `bench`     | Measure parse, mesh, render, and PNG timings                                                                |
| `animate`   | Render a keyframed camera clip to MP4 or GIF                                                                |
| `materials` | Report resource-pack coverage for the scene                                                                 |
| `capacity`  | Print detected CPU/memory capacity and suggested worker/thread settings                                     |
| `serve`     | Long-lived worker over the stdio JSON protocol                                                              |
| `supervise` | Spawn and route jobs across multiple worker processes                                                       |

## Examples

```bash
# Manifest
blockscope inspect model.litematic --json
blockscope inspect model.litematic --json --compact

# Validation and statistics
blockscope validate model.litematic
blockscope stats model.litematic --json

# Mesh export
blockscope mesh model.litematic --obj out.obj
blockscope mesh model.litematic --ply out.ply

# Resolution, anti-aliasing, and multi-view
blockscope render model.litematic --output out.png \
  --width 2048 --height 2048 --supersample 2 --threads 4
blockscope render model.litematic --output out.png --views 45,225

# Huge structures
blockscope render huge.litematic --output huge.png --stream-mesh
blockscope render huge.litematic --output huge.png --stream-mesh --greedy-mesh
blockscope render huge.litematic --backend cpu --band-rows 64 --output bands.png
blockscope render blocks.litematic --backend dda --output experimental.png

# Material coverage
blockscope materials model.litematic --client-jar client.jar --json

# Animation (requires ffmpeg 4.4 or newer)
blockscope animate model.litematic --output out.mp4 \
  --keyframe 0:45:30 --keyframe 6:405:30 --fps 30
blockscope animate model.litematic --output out.gif \
  --keyframe 0:45:30 --keyframe 4:405:30 --background transparent

# Capacity
blockscope capacity --json
# Terminal image rendering (Kitty, iTerm2, Sixel, Halfblocks/Truecolor)
blockscope render model.litematic --terminal
blockscope render model.litematic -t --terminal-protocol kitty
blockscope render model.litematic -t --no-file
blockscope preview model.litematic -t
```

A single view writes `out.png`. Multiple views write `out-45.png`, `out-225.png`, and so on. In `serve` mode the names are `{id}.png` for one view or `{id}-{yaw}.png` for multiple views. When a complete mesh is available, multiple views render concurrently within the `--threads` budget; output order is preserved, and each view is written and released before the next batch.

`animate` samples the keyframed camera into a video. A keyframe is `TIME:YAW:ELEVATION` in seconds and degrees; repeat `--keyframe` for each one. MP4 uses H.264 and requires an opaque background and even dimensions. GIF supports 1-bit transparency. `--ffmpeg` selects an external executable; the minimum supported version is 4.4. `--encoder auto` probes hardware encoders at the output size on first use and falls back to libx264; `software` forces libx264, and an explicit hardware encoder that is not compiled or usable fails with `ENCODER_UNAVAILABLE` instead of falling back silently. `--json` reports aggregate GPU stage timings under `gpuStages` when the GPU backend is used.

Without `--force-limits`, a clip is limited to 60 seconds and 1,800 frames.

| Option | Description |
| --- | --- |
| `--output <PATH>` | Output path; default `animate.mp4`. The extension selects MP4 or GIF when `--format` is absent |
| `--format mp4\|gif` | Force the container format |
| `--keyframe TIME:YAW:ELEV` | Repeat for each keyframe; times must increase |
| `--duration <SECONDS>` | Clip length; defaults to the last keyframe time |
| `--fps <N>` | Frames per second, 1-60; default 30 for MP4 and 15 for GIF |
| `--no-loop` | Exclude the duplicate endpoint from a looping clip |
| `--easing linear\|smooth` | Camera interpolation; default `linear` |
| `--encoder auto\|software\|nvenc\|qsv\|amf\|videotoolbox\|vaapi` | Encoder; default `auto` |
| `--quality low\|medium\|high` | Encoder quality; default `medium` |
| `--ffmpeg <PATH>` | External ffmpeg executable (4.4 or newer) |
| `--json` | Print the video report as JSON |

Terminal images are fitted to the visible grid: when the rendered pixel size would exceed the window, the next cell dimension is requested so the terminal scales the image down while keeping its aspect ratio. The summary is printed first and the image last, so text cannot scroll it out of view. Inside `tmux` or `screen`, which drop graphics sequences unless passthrough is enabled, auto-detection falls back to half blocks; pass `--terminal-protocol` to override that. When stdout is not a terminal (a pipe, a log, a captured shell), a warning is printed because the escape sequences cannot be displayed.

Ordinary entities and block-entity details are included by default in `render`, `mesh`, `animate`, `bench`, and `materials`. `--no-entities` omits ordinary entities and attachments without affecting signs. `--no-block-entity-details` omits NBT-dependent details while retaining base models. The flags are independent and also set inherited request defaults for `serve` and `supervise`. They do not change parsing; `--ignore-block-entity-nbt` remains separate. JSON outputs include a versioned `renderReport` with effective content flags, bounds, statistics, diagnostics, and the actual backend. DDA rejects replacement scenes with `DDA_REPLACEMENT_UNSUPPORTED`; use `--backend cpu` rather than omitting or duplicating geometry.

Base models such as banners can extend outside their block even without saved block-entity NBT. CLI streaming selection retains the prepared full mesh for those models, including with both content layers disabled, so camera fitting uses their complete bounds. Service streaming rejects these scenes explicitly.

`materials --json` preserves block coverage fields and adds `renderMaterials` (merged texture count/bytes, missing paths, and actual textured versus color-only quads). Its `renderReport` includes entity, attachment, item, text, and block-detail preparation diagnostics without serializing source NBT or texture pixels.

## Common Options

| Option                                                         | Description                                                                                                                       |
| -------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------- |
| `--client-jar <PATH>`                                          | Read blockstates/models/textures directly from a Minecraft client jar                                                             |
| `--assets <DIR>`                                               | Read from an extracted `assets/` directory                                                                                        |
| `--resource-pack <PATH>`                                       | Overlay a directory, zip, or jar; takes precedence over the base                                                                  |
| `--texture-filter nearest\|linear`                             | Texture sampling; default `nearest`                                                                                               |
| `--width` / `--height`                                         | Output size; default `1024x1024`, maximum 4096 per side                                                                           |
| `--supersample <1-4>`                                          | Supersampling factor; default `2`                                                                                                 |
| `--views <LIST>`                                               | Comma-separated unique yaw angles, e.g. `45,225`; at most 64                                                                             |
| `--yaw` / `--elevation`                                        | Single-view horizontal/elevation angles                                                                                           |
| `--sphere-fit`                                                 | Fit a rotation-invariant bounding sphere instead of the yaw-dependent silhouette; keeps turntable framing stable                 |
| `--background transparent\|#RRGGBB[AA]`                        | Background; default transparent                                                                                                   |
| `--lighting flat-v1\|simple-ao-v1`                             | Lighting profile; default `simple-ao-v1`                                                                                          |
| `--threads <N>`                                                | Mesh/rasterizer threads; `0` uses available parallelism, capped at 256                                                            |
| `--backend cpu\|gpu\|auto\|dda` | Default `auto`. `cpu` is the byte-exact reference. `gpu` requires hardware. Experimental `dda` renders one PNG with blocks, retained entities, items and sign text. |
| `--band-rows N` | Band height in final rows for a single CPU or DDA PNG. Range 1 through the image height. |
| `--auto-policy existing\|cost` | Opt in to the experimental cost policy for a single PNG. The default policy is `existing`. |
| `--pixel-budget-mib MIB` | Positive CPU raster pixel-buffer budget for the cost policy, in MiB. |
| `--precision exact\|fast`                                      | CPU projection precision; default `exact`; `fast` stores screen points as f32 and trades a small pixel difference for speed and memory |
| `--stream-mesh [auto\|on\|off]`                                | Build and render mesh in page chunks without retaining the full mesh; default `auto`; `off` retains the full mesh                 |
| `--greedy-mesh`                                                | Merge coplanar unit faces with identical material and lighting; useful for large flat or repetitive surfaces, disabled by default |
| `--quantize-mesh`                                             | Round fluid and plant vertices to a 1/1440 block grid; lowers mesh memory at the cost of a small pixel difference, disabled by default |
| `--force-limits`                                               | Raises input, scene, mesh, and pixel caps; can exhaust memory                                                                     |
| `--ignore-block-entity-nbt`                                    | Skip block-entity NBT, including sign text; opt-in for geometry commands                                                         |
| `-t, --terminal`                                               | Render and display the image directly in the terminal                                                                             |
| `--terminal-protocol <auto\|kitty\|iterm2\|sixel\|halfblocks>` | Specify terminal graphics protocol; defaults to auto-detection                                                                    |
| `--terminal-width <COLS>` / `--terminal-height <ROWS>`         | Target display width in columns and height in rows                                                                                |
| `--no-file`                                                    | Render only to the terminal without writing an output PNG file                                                                    |
| `--color auto\|always\|never`                                  | Color policy for help, errors, and human output; default `auto`                                                                   |

`render` keeps `TileEntities` by default. Explicitly skipping block-entity NBT also removes sign text.

For a single PNG, `--backend cpu --band-rows N` limits the live pixel buffers
to N final rows plus their supersamples. Choose 1 through the output height.
The encoder preserves the original PNG bytes and writes a temporary file next
to the target before replacement. Geometry may use additional temporary disk.
Smaller bands can add I/O. Multiple views, terminal display and `--no-file`
are incompatible. `--stream-mesh` separately controls geometry preparation.
The renderer selects the full mesh for retained entities and sign text,
including legacy signs with only Text2, Text3 or Text4. CPU bands preserve
these glyphs. The service rejects forced streaming when it would omit text.

### Experimental DDA rendering

Only `render --backend dda` selects the experimental CPU ray renderer. It writes
one PNG, defaulting to 64 final rows per band or the image height if smaller.
Use exact precision and the default mesh mode. Multiple views, terminal output,
greedy or quantized meshes and explicit mesh streaming on/off are rejected.
The normal CPU and GPU choices remain available without experimental flags.

DDA combines block hits with retained entities, items and sign text at each
sample. Supply the same textures and fonts as for CPU rendering. Passing
`--ignore-block-entity-nbt` omits sign text and other block-entity details,
but keeps ordinary entities. Recovering a truncated list can skip later records.

The DDA JSON includes the backend, band size, ray counts, skipped sections
and memory peaks. `supplementalGeometry` is true when at least one supplemental
quad was generated, even if it is hidden in this view. An empty chest record
alone leaves it false. Transparent overlaps can differ from the CPU reference.

### Automatic selection

Try the cost candidate on a single PNG.

```sh
blockscope render model.litematic --auto-policy cost --width 768 --height 768 --supersample 1 --threads 4 --output scene.png --json
blockscope render model.litematic --auto-policy cost --width 1024 --height 1024 --supersample 1 --pixel-budget-mib 4 --output bands.png
```

After a successful render, stderr contains one JSON record prefixed with `auto-decision `. Read `executed` for the actual path, `recommendation` for the suggested path, `dda.reason` for eligibility and `decisionUs` for selection overhead. Supported configurations also include estimated milliseconds. Stdout retains the usual render statistics. Run a separate `render --backend dda` command to try DDA.

The frozen CPU/DDA fit covers large, two-layer slabs on a Windows x86-64 Core i5-13490F CPU release build with four workers, 1× sampling, the default camera and built-in colors. Retained entities, block entities, external assets, explicit mesh options and scenes outside the calibration profile use the raster path. CPU-only builds can skip the GPU policy's mesh sampling.

A pixel budget selects CPU bands when the full CPU raster exceeds the reservation. The second example selects 128 rows. If the CPU fallback fits, a GPU build still uses its normal backend policy. The budget covers CPU raster pixel buffers. The scene, mesh, textures, encoder and temporary storage consume additional resources. With no pixel budget, the candidate uses the full-frame raster policy.

The default backend is `auto`. It uses the CPU for small scenes and the GPU
when a hardware adapter, the f32 precision guard, the 60 percent VRAM budget,
and the measured cost model predict a win. `gpu` streams pages for a single
view; multi-view GPU jobs retain the full mesh so one upload feeds every view.
If the binary was not built with `--features gpu`, no hardware adapter exists,
or the adapter is software-only, `auto` uses the CPU. An explicit `gpu` request
fails with `BACKEND_UNAVAILABLE` instead. GPU output is visually close to the
CPU reference but is not byte-exact across drivers, so golden PNGs and
determinism guarantees remain on `cpu`.

The default `--precision exact` projects translucent faces in f64 when their
compact local coordinates round-trip without loss. This preserves coverage
near pixel centers. Other faces retain compact screen coordinates. CPU and
DDA use the same depth for coincident axis-aligned faces. Overlapping
transparent layers may still differ in color due to ordering or blending.

`--precision fast` only affects CPU projection. It stores screen points
as f32, which shrinks the projected table
and speeds up projection and tile reads, but can change edge coverage and
nearest-neighbor texture sampling on a small fraction of pixels. Use it for
previews or throughput, not for byte-for-byte comparisons. The GPU backend
ignores the setting.

## Terminal Style and Progress

Running `blockscope` without arguments prints the static welcome screen and exits immediately. The wordmark chooses its layout from the terminal width and height at print time; redirected output uses the compact mark. After the process exits, the terminal owns those characters and may reflow them on resize; the program can no longer control them.

The wordmark steps down with the terminal width and height: an 82-column banner, a 59-column compact mark, a 47-column small mark, and finally a plain text title with only the most useful commands. Redirected output uses the compact mark.

`--color` is accepted before or after the subcommand and controls help, errors, and human-readable results:

| Value            | Behavior                                         |
| ---------------- | ------------------------------------------------ |
| `auto` (default) | Color only on a terminal; `NO_COLOR` disables it |
| `always`         | Emit color even through a pipe                   |
| `never`          | Never emit color                                 |

`--json` output is always plain JSON and is never affected by `--color`.

`render`, `bench`, `mesh`, and `materials` show progress on stderr when stderr is a terminal: parsing, materials, mesh page counts, and tile percentages for single-view rasterization. Multi-view renders show a view counter; streaming compositing uses indeterminate stages. Progress turns off when stderr is not a terminal, with `--json`, when `CI` is set, with `NO_COLOR`, or with `--color never`. It never writes to stdout or changes piped output. Bars shrink or fall back to a bare counter on narrow terminals and reflow after a window resize.

## Exit Codes

- `0`: success
- `1`: internal error
- `2`: invalid input, parse failure, or resource limit

## See Also

- [Materials and Resource Packs](/user/materials)
- [Limits and Security](/user/limits)
- [Service Mode](/user/service)
- [中文](/zh/user/cli)
