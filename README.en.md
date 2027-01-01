# Blockscope

[![CI](https://github.com/Linvin-1233/Blockscope/actions/workflows/ci.yml/badge.svg)](https://github.com/Linvin-1233/Blockscope/actions/workflows/ci.yml) · [简体中文](README.md)

Blockscope is a headless Minecraft schematic renderer written in Rust. It reads Litematica `.litematic` files directly and produces PNG previews or camera animations in MP4 or GIF. It runs without a game client or a graphical desktop.

A schematic hosting site can generate thumbnails on upload, show a build from several angles, and count the blocks needed to build it. The CLI handles individual files. For batch jobs, a backend can keep `blockscope serve` running and send JSON over standard input and output to reuse loaded assets. `blockscope supervise` distributes jobs across multiple renderer processes.

## What gets rendered

Render a schematic with the current source build:

```sh
blockscope house.litematic
blockscope house.litematic --size 4k --jar client.jar -o view.png
blockscope house.litematic --size 4096 --ss 4
```

The default is `house.png` (1024×1024) in the current directory. If it exists, Blockscope tries `house-2.png`, `house-3.png` and so on. `-o` sets a path and allows replacement. Blockscope selects the nearest installed vanilla client and falls back to built-in colors. It neither bundles nor downloads game assets. Run `blockscope -h` for common options. With v0.6.1, insert `render` before the filename.

The summary shows file sizes, schematic counts, textures, elapsed time and peak memory where available. Use `-q` for paths only or `--verbose` for details. `--supersample` (`--ss`) accepts 1–4, default 2. Higher values smooth edges and take longer without changing image dimensions.

The scene stays as it was when the schematic was saved. The camera can orbit a build, but redstone circuits do not run and water does not keep flowing. MP4 and GIF export requires ffmpeg 4.4 or later.

[Release v0.6.1](https://github.com/Linvin-1233/Blockscope/releases/latest) runs on Windows, Linux, and macOS. It adds entities and sign text, an explicitly selected experimental DDA backend, automatic backend diagnostics and pixel budgets, and 3D rendering library sessions and diagnostic examples behind the `gpu` feature—not a new CLI viewer command. See the [documentation](https://blockscope.linvin.net/user/features) for capabilities and limitations.

## Contributing

Run `just check` or `cargo xtask check` before submitting a change. Keep Minecraft clients, game assets, resource packs, and private schematics out of the repository. See the [contribution guidelines](CONTRIBUTING.en.md).

## License

MIT
