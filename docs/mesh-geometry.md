---
title: "Block Mesh Geometry"
description: "Page neighborhoods, face culling, built-in models, fluid surfaces, vertex precision, mesh counts, and OBJ/PLY export contracts."
---

Block mesh generation resolves scene cells, evaluates neighboring blocks across page boundaries, and emits visible model faces. The manifest's `statistics.nonAir` counts stored non-air cells, not visible faces.

A cross-page culling example uses identical glass blocks at `[-1,0,0]` and `[0,0,0]` in separate regions, surrounded by air. With built-in colors and default mesh options, `blockscope mesh model.litematic --json` produces `pages = 2`, `quads = 10`, and `vertices = 40`, with all 10 faces in `translucentQuads`. Both faces at the shared boundary are culled. A count discrepancy requires checking region precedence, neighbors, model selection, and mesh options.

## Region lookup and page neighborhoods

`SceneBlockView` looks up blocks in scene coordinates. The last region covering a cell wins, even if it supplies air. See [Litematic Format](/litematic-format) for region order and local coordinates.

Each page covers 16 × 16 × 16 cells. On each axis, the page key is `floor(coordinate / 16)` and the page origin is `key × 16`. A block at X = −1 belongs to page −1, with origin −16 and local X = 15. Its right neighbor has both local X and page origin X equal to 0.

- The builder reads a one-block border around the page, giving an 18 × 18 × 18 neighborhood. Only the inner 16³ cells emit geometry. Culling, ambient occlusion, and fluid heights can all use neighbors on other pages.
- Air-only pages need no block mesh, but `resolve` still returns the air state. If any region has a non-air cell on a candidate page, the builder considers every region covering that page. Pages left with no faces after overlap resolution or culling do not enter the full block mesh.
- Pages own models without clipping their vertices. Banners and signs can extend past a page boundary. In source builds, render preparation expands the drawing bounds for overhanging models and entities. The file manifest's `bounds` still describes the region boxes.

## Face culling rules

For an ordinary model, each face checks the neighbor in its `cullface` direction. A face without `cullface` stays. It also stays if the neighbor is missing or air. Either of the following removes the face:

1. The neighbor is a full cube and its block layer is `opaque`.
2. For blocks other than leaves, the neighbor has the same canonical state, including the name and all properties. Region-local palette IDs do not determine equality.

As in Minecraft's Fancy graphics mode, adjacent leaves keep both faces at their shared boundary, even across pages. Only an opaque full cube hides a leaf face. This lets deeper leaves show through gaps in the texture.

| Adjacent full blocks | Interface that survives | Default quad count |
| --- | --- | --- |
| Stone and stone | Neither face; both are occluded | 10 |
| Glass and glass in the same state | Neither face; the states match | 10 |
| Leaves in the same state | Both faces | 12 |
| Stone and glass | The stone face toward the glass | 11: 6 opaque and 5 translucent |
| Translucent glass in different states | Both faces | 12 |

The same-state rule applies to partial shapes **without checking whether the faces touch**. For example, two bottom slabs stacked vertically leave half a block of space between them, yet the upper slab can lose its bottom face. Different partial states do not split their interface by the actual area of contact either.

End portals and end gateways are exceptions. A portal draws only an upper surface at `12/16` and a lower surface at `6/16` of a block, regardless of neighbors. A gateway starts with six faces. It loses a face only when opaque boundary rectangles on a known neighbor fully cover the opposing face. Neither another gateway nor an unknown block counts as full coverage.

### Vertex ambient occlusion

When the model enables ambient occlusion (AO), a face with `cullface` samples only vertices at block-face corners. Looking outward along the normal, it checks the two side cells and the diagonal cell around the corner. If both sides occlude, the level is 0. Otherwise it is `3 − number of occluding cells`. Levels 0–3 give brightness factors of approximately `0.55, 0.70, 0.85, 1.00`. Unsampled vertices and generated fluid faces use level 3.

## Model and material resolution

`BlockCatalog` resolves a canonical state to a model, color, layer, and `known` flag. Without a pack, `ColorBlockCatalog` uses original approximate colors from `crates/mesh/data/color-palette.json`. It checks exact entries before matching families such as dyes, wood, ores, plants, and base materials. For instance, `quartz_pillar` and `chiseled_quartz_block` can inherit the color of a quartz block.

An unrecognized color falls back to magenta with `known = false` and contributes to `unknownBlocks`. Its layer is `opaque` except for leaves, which remain `cutout`. A state with no dedicated shape gets a full cube. Air, `barrier`, `light`, and `structure_void` get empty, non-occluding models. Stone is typically `opaque`; leaves, rails, and plain glass panes are `cutout`; water, glass, stained glass panes, ice, slime blocks, and honey blocks are `translucent`.

With a client JAR or resource pack, a resolved ordinary block model takes precedence. If it is missing, the builder can use a dedicated model such as a chest or sign, or a built-in shape. Ordinary fallback shapes can use `particle`, a per-face texture choice, or the built-in color. Faces can specify their own layer, UVs, tint, and shade flag. `unknownBlocks` counts the `known` flag, not missing textures. See [Resource-Pack Materials](/textures).

### Built-in shapes

Lengths in the table are in sixteenths of a block. For box-based shapes, the builder combines boxes on a 16³ voxel grid **inside one block**, removes interior faces, and merges exposed coplanar patches into rectangles. Only block-boundary faces get cull directions. A solid model with no extra faces uses the six-face cube. This step does not require `--greedy-mesh`.

| Blocks | State inputs | Built-in geometry and limits |
| --- | --- | --- |
| Slabs, stairs | Slab `type`; stair `facing` and `half` | Top, bottom, or double slabs. Stairs stay straight regardless of corner `shape` |
| Carpet, snow | Snow `layers=1..8` | Carpet is 1 unit thick. Each snow layer adds 2 |
| Doors, trapdoors | `facing`, `open`, plus `half` for trapdoors | Panels 3 units thick. Doors ignore hinge side |
| Fences, gates | Four connections; gate `facing` and `open` | Two bars per fence connection. A post and panel approximate the gate |
| Walls, panes, iron bars | `north/east/south/west`, plus wall `up` | Wall arms are 8 units wide, with equal heights for `low` and `tall`. Panes and bars use a central post and arms, or a thin panel when isolated |
| Buttons, pressure plates | Button `face`, `facing` | Buttons mount on a floor, wall, or ceiling. Plates measure 14 × 1 × 14 |
| Torches, ladders | Name, `facing` | Slim torch post, offset to the side for wall torches. Ladders use a side panel 2 units thick |
| Rails, lily pads, cacti, cross plants | Name | Rails and lily pads measure 16 × 1 × 16, with no rail slopes. Cacti measure 14 × 16 × 14. Cross plants use two double-sided planes |
| Redstone wire | `power=0..15` | Double-sided plane `1/64` block above the floor. Color interpolates from `#380000` to `#FF2020` using `sqrt(power / 15)` |
| Regular, trapped, copper, and ender chests; barrels | Chest `facing` and `type` | Body, lid, and latch differ for single, left, and right halves. Ender chests are always single. Barrels are full blocks |
| Shulker boxes, beds | `facing`, plus bed `part` | Closed shell and lid. Each bed half has its two outer legs |
| Signs, hanging signs, banners, heads | `facing` or `rotation`, plus hanging sign `attached` | Wall and freestanding supports differ. Rotation advances in 22.5° steps. Banners use their base dye and heads use static models by type |
| Lecterns, enchanting tables, bells | `has_book`, `attachment`, `facing` | Lecterns add a book only when present. Enchanting tables add a static book. Bells hang from their supports |
| Decorated pots, beacons, conduits, copper golem statues | Block type and applicable state | Dedicated static models. A conduit is a centered 6 × 6 × 6 cube |
| Water, lava, waterlogged blocks | `level`, `waterlogged`, and neighbors | Neighbor-dependent surfaces rather than fixed-height boxes |

Block state determines a sign's orientation and supports. The text comes from its block entity. In source builds, `mesh` can also include ordinary entities, items, and block entity details. When replacement geometry owns a cell, the builder skips only the base model there, retaining its occlusion, AO, and water layer. `moving_piston` has no static body of its own. Its carried block and piston head depend on saved state. To isolate base models, use `--no-entities --no-block-entity-details`.

## Fluid corner-height calculation

Water and lava are evaluated separately. For `level=0` or `8..15`, the resting column height is `8/9` of a block. For `1..7`, it is `(8 − level) / 9`. The same fluid above fills the column to 1 and hides its top. Adjacent cells of the same fluid lose shared faces even at different levels. Full opaque neighbors also hide sides and bottoms.

Each top corner starts with its own column and the two edge neighbors. Include the diagonal only if at least one edge neighbor contains the same fluid. If any participating column is full, the corner height is 1. Otherwise:

- Columns at `8/9` get weight 10. Other participating columns get weight 1.
- Exclude full opaque non-fluid cells. Air, non-occluding dry blocks, and other fluids contribute a height of 0.
- The height is `Σ(height × weight) / Σweight`. For an isolated water source surrounded by air, each corner sits at `(10 × 8/9) / (10 + 1 + 1) = 20/27` of a block, not `8/9`. Sloping tops still carry an upward normal.

A non-occluding block with `waterlogged=true` keeps its own model and adds a water-source layer without clipping the water to the model's outline. Full opaque blocks get no water layer. Kelp and seagrass count as waterlogged by default. Bubble columns count as water directly.

## Mesh data and precision

Scene coordinates use `i64` and page origins use three `i32` values. Read page-local vertices with `MeshPage::quad_positions` and add `origin` to get scene coordinates. At large coordinates, convert both terms to `f64` before adding to preserve the fractional part. Read normals with `MeshPage::quad_normal`. Ordinary cube faces wind counterclockwise from outside, with outward normals.

| Data or option | Contract |
| --- | --- |
| Default positions | If every component of all four vertices round-trips exactly through `i16 / 16`, store integers. Otherwise keep the whole face in the page's `f32` table |
| `--quantize-mesh` | Round block mesh coordinates to the nearest `1/1440` block. Ideal rounding error is at most half a step per axis. Values outside `i16` still use floats. Rotated models and fluid edges can shift slightly |
| UVs and normals | `Quad::uvs` returns signed Q12. Divide by 4096 or call `decode_uv`. The range is `[-8, 8)` and encoding clamps out-of-range values. Axis normals use integers; other normals use the float table |
| `--greedy-mesh` | Merge only coplanar, axis-aligned unit faces on one page with the same direction, material, shading, and matching uniform AO. Exclude translucent faces. Textures must repeat in whole periods. Textured merges span at most 7 blocks per axis and must keep UVs in range |
| Rust `MeshBuildOptions.structured` | Keep the quad stream and add `Mesh.states` and per-page `BlockInstance` records. `visible_quads` indexes the shared model. Skip the corresponding half-open page `quad_range` when drawing an instance to avoid drawing it twice. Cells with no visible model faces and pure fluids emit no instance. Draw waterlogged layers separately. Combining this option with greedy merging returns `INVALID_MESH_OPTIONS` |

Serial, parallel, and streaming block builds deliver pages in origin order. `--threads 0` uses available parallelism, capped by the job count and 256 workers. Streaming delivers batches, but limits apply to the entire mesh. Entity pages append after the block pages and can have the same origins. Do not deduplicate pages by origin.

## Mesh counts, limits, and exports

```sh
blockscope mesh model.litematic --json
blockscope mesh model.litematic --no-entities --no-block-entity-details --json
blockscope mesh model.litematic --obj model.obj --ply model.ply
```

For default native full-frame CPU stills with streaming, `blocksVisited` and `blocksRendered` both count non-air cells after region overlap resolution. `unknownBlocks` counts those cells with `known = false`. Later regions win, including air. All three counts are independent of the view. Earlier candidate-page and visibility filters could include air or omit hidden blocks. `pages` now counts block pages hit by samples plus supplemental pages. Previously, block pages counted when they produced geometry.

For full meshes and explicit mesh options, `blocksVisited` counts cells owned by a region after overlap resolution on candidate pages, including air. `blocksRendered` counts non-air cells before face culling, even fully enclosed blocks. Entities add pages, quads, and vertices, not block counts. `vertices = 4 × quads`, and the three layer counts should sum to `quads`. See `renderReport` for supplemental content.

`MeshLimits` defaults to 65,536 pages, 5,000,000 quads, and 20,000,000 vertices. By default the CLI takes the smaller of the quad cap and `suggestedMaxQuads` from `blockscope capacity --json`, adjusting the vertex cap accordingly. Blocks and extra geometry share the budget. Indexing candidate pages can already hit the page cap. Block mesh limits return `PAGE_LIMIT_EXCEEDED` or `MESH_LIMIT_EXCEEDED`. An unrepresentable page key or origin returns `COORDINATE_OVERFLOW`. The CLI exits with code 2.

Both exporters restore page origins and write four vertices per face. The same mesh produces identical bytes. OBJ writes positions, normals, and quad faces without UVs or a material file. ASCII PLY writes double-precision positions and vertex RGBA from the quad, not sampled texture colors. Both use a fixed pose rather than turning models toward the viewer's camera.

For cross-page glass and the stone–glass interface, see `crates/mesh/tests/builder.rs`. In the same directory, `surface.rs`, `fidelity.rs`, `greedy.rs`, `builder/structured.rs`, and `export.rs` cover special surfaces, fluids and quantization, merging, instance ranges, and exports. See the [CLI reference](/user/cli) for all options.
