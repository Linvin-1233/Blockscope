# Capability Map: Projection Memory and Hierarchical DDA

V1 scope approved on 2026-12-11. Both CPU paths are implemented.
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
| `hierarchical-dda-backend` | Experimental independent CPU DDA renderer using section-local paletted voxel data, hierarchical skipping, exact model ray intersections, and explicit transparency semantics | `blockscope-scene`, material snapshots, camera, `row-band-output` only for its output policy |

Dependency direction: `hierarchical-dda-backend` may consume the band-output
abstraction, but `row-band-output` has no dependency on DDA and must land and be
verifiable on its own. DDA must not be placed inside the existing triangle
rasterizer as an implicit alternative path.

## Approved V1 scope

- [Row-band output](row-band-output-spec.md) covers single-view CPU PNG files.
  It bounds pixel storage, preserves decoded RGBA and encoded PNG bytes, and
  accounts separately for geometry and existing full-frame consumers.
- [Hierarchical DDA](hierarchical-dda-backend-spec.md) covers opt-in CPU block
  rendering. Retained entities, block entities and sign text cause an explicit
  rejection. Image checks use an independent ray reference and separately
  account for proven differences from rasterized transparency.

## Build Order

1. Follow the [row-band plan](row-band-output-plan.md) through RB10.
   Verify the module independently, with byte-exact PNG output.
2. After that checkpoint, follow the [DDA plan](hierarchical-dda-backend-plan.md)
   through D16. Keep the experimental CPU backend opt-in.
3. Decide from measured Forbidden City parity, throughput, preparation time,
   and peak memory whether to proceed to a GPU compute implementation.

Both plans are approved. The [shared checklist](todo.md#分带输出与分层-dda-v1)
tracks implementation and verification separately from specification approval.

The earlier page-level occlusion proposal remains a separate optimization and
is not silently replaced or implemented by this work. Greedy mesh remains an
independent opt-in mesh option. Far-distance LOD/impostors are explicitly out
of scope because they lose projection detail.
