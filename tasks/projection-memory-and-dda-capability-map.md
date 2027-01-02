# Capability Map: Projection Memory and Hierarchical DDA

V1 scope approved on 2026-12-11. The experimental ray backend was later removed.
See [measurement results](../docs/performance.md#hierarchical-dda).
The private Forbidden City comparison remains unverified.

## Context

The local Forbidden City fixture contains 122 regions and about 477M non-air
blocks. The measured 1024x1024/ss1/12-thread CPU/jar path generated 276,980,650
triangles, including 25,212,690 translucent triangles. The 2048x2048 run had the
same triangle count and similar stage times. The bottleneck is geometry
preparation and overlapping surfaces, not blank pixels.

The existing streaming renderer also keeps a full-frame f32x4 color buffer and
f64 depth buffer, or 24 bytes per internal pixel before output and geometry
costs. This scales with pixel count and supersampling squared.

The public Tuff-DDA-Renderer source (MIT) demonstrates a different architecture:
16^3 paletted sections with 4^3 occupancy masks, ray/quad intersection for
non-cube models, front-to-back translucent accumulation, and row-band output.
It is a reference for design, not a measured Blockscope result.

## Module Map

| Module id | Responsibility | Depends on |
|---|---|---|
| `row-band-output` | Bound internal pixel storage by rendering and encoding horizontal image bands without changing geometry or output | Existing `StreamingRenderer`, camera, and PNG encoder |

## Approved V1 scope

- [Row-band output](row-band-output-spec.md) covers single-view CPU PNG files.
  It bounds pixel storage, preserves decoded RGBA and encoded PNG bytes, and
  accounts separately for geometry and existing full-frame consumers.

## Build Order

1. Follow the [row-band plan](row-band-output-plan.md) through RB10.
   Verify the module independently, with byte-exact PNG output.

The [shared checklist](todo.md#分带输出与分层-dda-v1)
tracks implementation and verification separately from specification approval.

The earlier page-level occlusion proposal remains a separate optimization and
is not silently replaced or implemented by this work. Greedy mesh remains an
independent opt-in mesh option. Far-distance LOD/impostors are explicitly out
of scope because they lose projection detail.
