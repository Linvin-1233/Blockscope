---
title: "User Guide"
description: "Installation, rendering, deployment, and troubleshooting guides."
---

## Local schematics

| Task | Guide |
| --- | --- |
| Install Blockscope and render a PNG | [Installation and quick start](/user/getting-started) |
| Check support and limitations for entities, sign text, and rendering backends | [Features and limitations](/user/features) |
| Load vanilla or custom textures | [Materials and resource packs](/user/materials) |
| Count blocks, adjust the camera, or export a mesh or video | [CLI reference](/user/cli) |
| Diagnose errors or unexpected output | [Troubleshooting](/user/troubleshooting) |

## Batch rendering

[Service mode](/user/service) processes repeated image or video jobs. `serve` starts one worker, and `supervise` manages a worker pool. Both can run in [Docker](/user/docker).

[Cloudflare Workers](/user/cloudflare-workers) provides PNG rendering over HTTP. Deployments that accept uploads must account for the [resource limits and security boundary](/user/limits).

[Changelog](https://github.com/Linvin-1233/Blockscope/blob/main/CHANGELOG.en.md) · [Contributing](https://github.com/Linvin-1233/Blockscope/blob/main/CONTRIBUTING.en.md) · [Code of conduct](https://github.com/Linvin-1233/Blockscope/blob/main/CODE_OF_CONDUCT.en.md)
