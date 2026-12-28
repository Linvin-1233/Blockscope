# Blockscope

[![CI](https://github.com/Linvin-1233/Blockscope/actions/workflows/ci.yml/badge.svg)](https://github.com/Linvin-1233/Blockscope/actions/workflows/ci.yml) · [简体中文](README.md)

Blockscope is a headless Minecraft schematic renderer written in Rust. It reads Litematica `.litematic` files directly and produces PNG previews or camera animations in MP4 or GIF. It runs without a game client or a graphical desktop.

A schematic hosting site can generate thumbnails on upload, show a build from several angles, and count the blocks needed to build it. The CLI handles individual files. For batch jobs, a backend can keep `blockscope serve` running and send JSON over standard input and output to reuse loaded assets. `blockscope supervise` distributes jobs across multiple renderer processes.

## What gets rendered

The built-in shapes and colors work on the CPU alone. To render with game textures, supply your own Minecraft client jar or resource pack. Blockscope ships without game assets.

The scene stays as it was when the schematic was saved. The camera can orbit a build, but redstone circuits do not run and water does not keep flowing. MP4 and GIF export requires ffmpeg 4.4 or later.

[Release v0.6.0](https://github.com/Linvin-1233/Blockscope/releases/latest) runs on Windows, Linux, and macOS. It adds entities and sign text, an explicitly selected experimental DDA backend, automatic backend diagnostics and pixel budgets, and 3D rendering library sessions and diagnostic examples behind the `gpu` feature—not a new CLI viewer command. See the [documentation](https://blockscope.linvin.net/user/features) for capabilities and limitations.

## Contributing

Run `just check` or `cargo xtask check` before submitting a change. Keep Minecraft clients, game assets, resource packs, and private schematics out of the repository. See the [contribution guidelines](CONTRIBUTING.en.md).

## License

MIT
