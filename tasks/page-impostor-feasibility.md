# Page Impostor Feasibility

**Status:** feasibility study, not an approved spec. No implementation
until the open questions are answered and a human approves the direction.
**Date:** 2026-12-03
**Context:** the `000001` material catalog is vertex-bound at 6.6 to 500
quads per screen pixel (`docs/performance-interactive.md`, "Why FSR-style
upscaling does not address `000001`"). Every page is drawn as about 49,000
quads that cover a few thousand pixels between them. This study asks
whether a page can instead be baked once into a texture per view direction
and drawn as one quad, and what that costs.

## Verdict

**Promising for the orthographic interactive path, and a product decision
before it is an engineering one.** The renderer already has every property
an impostor wants: a static scene, an orthographic camera (so an impostor
depends on direction only), 16^3 pages as the unit of residency and
culling, and a host cache that already keeps encoded records warm. The
geometry reduction is 49,000 to 1 per page. The cost is bake time on the
first view and on every camera turn past a slice boundary, and a
resolution at which a build's details disappear. Whether that trade is
acceptable for an interactive preview is not a question the renderer can
answer.

## Direct Answers

| Question | Answer |
| --- | --- |
| Does it reduce the geometry? | Yes, by the ratio of quads per page to one: about 49,000x on `000001`, about 256x on `000003`. |
| Does it fit the card? | Yes. At 64x64 RGBA per slice per page, 16 slices are 256 KB per page; `000001`'s 2,744 pages are 702 MB, under the 2.36 GB working set and below the 5.3 GB its geometry would need. At 32x32 it is 176 MB. |
| Does it change the image? | Yes, and that is the product question. At 4 pixels per block a door is 4 pixels tall; at 8 it is legible. `000001` is indistinguishable at 8 pixels per page; a build is not. |
| How many view slices? | Depends on the depth error tolerated. At 4 px per block and 5 degrees, a block 8 deep moves 2.8 px. Slices every 5 degrees is 72 yaw x 36 elevation; every 15 degrees is 24 x 12. A relaxed scheme stores depth per texel and reprojects, which cuts the slice count at the cost of a more expensive draw. |
| When does it bake? | On first sight of a page at a slice, and when the camera crosses into a slice the page has not been baked for. Each bake is one page's 49,000 quads into a small render target: a few milliseconds on the GPU, but it happens for every visible page at once on a turn. |
| Does it replace the residency path? | No. It is a second representation of a resident page. Pages the camera is close to draw geometry; pages far enough draw their impostor. The boundary is the distance at which a block is below the pixel size the impostor was baked at. |
| Does it change offline `render`? | No. The offline path is unchanged; impostors are interactive-only, like WBOIT. |

## Measured Evidence

Environment as in `docs/performance-interactive.md`: GTX 1650 SUPER 4 GB,
D3D12, release build, 26.2 client jar.

- `000001`: 2,744 pages, 130,003,384 quads, 1,244,160 bytes of texture.
  The geometry is 8,000x the texture.
- Per page at 4x zoom: about 23,000 compact quads plus 26,000 fallback
  records, projecting to about 7,400 pixels. 6.6 quads per pixel.
- Downsampled to 8 pixels per page and scaled back with nearest
  neighbour, the 4x render of `000001` is visually unchanged.
- `000003`: 4,232 pages at 256 compact quads each, 15 ms per frame with
  every page resident. Geometry is not its problem; an impostor would
  buy little and cost detail.
- A 64x64 RGBA8 slice is 16 KB; with a 16-bit depth per texel, 24 KB.

## Cost Model

Per page, per slice:

| Resolution | RGBA8 | + depth | `000001` all pages, 16 slices |
| --- | ---: | ---: | ---: |
| 32x32 | 4 KB | 6 KB | 264 MB |
| 64x64 | 16 KB | 24 KB | 1,058 MB |
| 128x128 | 64 KB | 96 KB | 4,233 MB (over budget) |

Bake cost: one page is one instanced draw of 49,000 quads into a
64x64 target. The compact pipeline already draws it in under a
millisecond at 720p; at 64x64 the vertex cost is the same and the
fragment cost vanishes. A turn that invalidates every visible slice
re-bakes `000001`'s 406 resident pages in roughly 0.2 to 0.4 s of GPU
time, in batches, behind the current frame. That is the latency to hide.

Draw cost: one quad per page, textured, depth-tested against the
geometry pass. 1,524 quads per frame on `000001` at 4x, from 20 million.

## Feasibility by Scene Class

| Class | Impostor helps? | Why |
| --- | --- | --- |
| Material catalog (`000001`) | Yes, decisively | 49,000 quads per page, uniform, no detail to lose at 8 px per page. |
| Opaque column (`000003`) | Marginally | 256 quads per page already; detail loss is the only effect. |
| Hollow build, far pages | Yes | Walls and roofs are flat at distance; interiors are culled anyway. |
| Hollow build, near pages | No | Doors, stairs, fences are the point; geometry stays. |
| Glass-heavy build | Poorly | An impostor is one opaque quad; transparency through a page needs the geometry. |
| Entity pages | No | Billboards and dynamic parts; keep geometry. |

The useful rule is distance: a page whose blocks project below the
impostor's texel size draws its impostor; nearer pages draw geometry.
For `000001` every page qualifies at every zoom; for a build only the far
ones do.

## What Exists Already

- Pages as the residency and culling unit (`PageResidencySession`,
  `PageGraph`), so a page can carry a second representation without a
  new partition.
- The compact instanced pipeline and the region uniform per page, so a
  bake is the existing draw into a smaller target.
- The host cache of encoded records, so a page that needs re-baking
  after eviction does not re-mesh.
- Render targets with depth (`targets::RenderTargets`), reusable for a
  bake target.
- The frame origin and camera-relative projection, so the bake can use
  the same vertex shader with a per-page camera.

## What Does Not Exist

- A per-page render target and a way to draw into a slice of a texture
  array. wgpu supports `TextureView` layers; the pipeline needs a
  per-layer colour attachment.
- A slice index from a view direction, and the invalidation rule when the
  camera crosses a slice.
- The draw path for the impostor quad: a textured quad with the page's
  depth range, depth-tested so geometry in front of it still wins.
- The decision rule per page per frame: impostor or geometry.
- Seam handling: a page's impostor is baked from its own geometry, so a
  block that overhangs the page boundary (plants, fences) is clipped at
  the slice edge and the neighbour's slice does not draw it. Either the
  bake includes a one-block margin from the neighbours or the seam is
  accepted.

## Risks

| Risk | Severity | Mitigation |
| --- | --- | --- |
| Detail loss on builds is unacceptable for a preview | High | Distance rule; measure on a real hollow litematic before committing. The private fixtures have none. |
| Re-bake latency on a turn is visible | Medium | Bake behind the frame in batches; draw the previous slice until the new one lands, as a one-slice lag. |
| Seams at page boundaries | Medium | Bake with a margin; or accept for the catalog and refuse for builds. |
| Transparency through impostors | Medium | Pages with translucent records keep geometry; the rule is per page. |
| Slice count explodes at high texel density | Medium | Depth per texel plus reprojection instead of dense slices; more shader, fewer slices. |
| It is LOD under another name | Decision | The 2026-11 feasibility note rejected LOD for losing projection detail. This is LOD for the interactive path only, and the offline render is unchanged. That boundary is what makes it a different decision. |

## Recommendation

Spike, not build. One page, one slice, one draw: take a single
`000001` page, bake it into a 64x64 target with the existing compact
pipeline, draw it back as a textured quad at the same camera, and compare
the pixels with the geometry render. Then turn the camera 5 degrees and
compare again without re-baking. Those two images answer the detail and
the slice questions more honestly than any estimate here. If the 5
degree image is acceptable at 64x64, the slice count is manageable; if
not, the depth-per-texel variant is the next spike.

Prerequisites before the spike: a hollow private litematic with doors and
windows, because `000001` and `000003` cannot show detail loss; and a
decision from the maintainer that an interactive preview may show far
pages as baked textures while the offline render never does.

## Open Questions

- Is "far pages are baked textures, near pages are geometry" an acceptable
  contract for the interactive preview? This is the product decision the
  whole study depends on.
- What texel size is the floor: 4, 8, or 16 pixels per block? The answer
  sets the memory and the detail at once.
- Slices or depth reprojection? Slices are simple and memory-heavy;
  reprojection is the opposite. The spike should try slices first.
- Can the bake reuse the host cache's `PageRecords` after the page has
  been evicted from the arenas, so re-baking never re-meshes? It should
  be free, since the records are already there.
- Does the occlusion BFS treat an impostor page as a wall? It must not:
  the graph is about geometry, and the impostor is a drawing decision.
