# Capability Map: Projection Memory and Hierarchical DDA

Status: proposed for review. This is the scope gate for two independently
shippable capabilities. It is not an implementation plan.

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

## Build Order

1. Specify and implement `row-band-output` first, with byte-exact output.
2. Specify and measure `hierarchical-dda-backend` as an opt-in experimental
   backend, initially CPU-only and without changing the default renderer.
3. Decide from measured Forbidden City parity, throughput, preparation time,
   and peak memory whether to proceed to a GPU compute implementation.

The earlier page-level occlusion proposal remains a separate optimization and
is not silently replaced or implemented by this work. Greedy mesh remains an
independent opt-in mesh option. Far-distance LOD/impostors are explicitly out
of scope because they lose projection detail.
