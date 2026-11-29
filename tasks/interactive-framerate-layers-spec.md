# Spec: Interactive Frame Rate Layers 2 and 3

**Status:** draft for review. Three layers are being built in parallel:
layer 1 is `tasks/compact-wboit-spec.md`; this spec covers layers 2 and 3.

## Objective

Raise `000001`-class frame rate beyond what the compact arena alone can
reach. Layer 1 (compact WBOIT) is expected to take the translucent pass on
`000001` from 3.27 s to under 0.5 s. After that the frame is bounded by
how much opaque geometry is drawn, and two independent levers remain:

- **Layer 2, culling.** Every benchmark so far uses an auto-fit camera that
  frames the whole scene, so frustum culling removes nothing and occlusion
  culling does not exist. A camera inside or near the scene needs both.
- **Layer 3, residency.** `000001` is 2.4 GB as a compact arena and only
  renders on a 4 GB card through the state fallback at 0.2 fps. Minecraft
  runs scenes this size because it keeps only nearby chunks resident. The
  existing `PageResidencySession` is the right shape but uploads 92-byte
  records into one buffer per page through the old pipeline, measured at
  0.6 s/frame for 919 pages.

## Layer 2: Culling

### Scope

- **Occlusion BFS over pages.** Build a page graph once at session open:
  for every occupied 16^3 page, a 6-bit mask of which neighbours are
  opaque-full (every block in that page is a full opaque cube). At frame
  time, starting from the camera's page (or the nearest visible page),
  breadth-first traverse pages reachable without crossing an opaque-full
  neighbour in that direction. Pages not reached are not drawn. This is
  the Sodium reference in `tasks/3d-interactive-engine-feasibility.md`,
  reimplemented; no code is copied.
- **Tight frustum per region.** `region_visible` projects the region AABB
  today. Keep that, but apply it to pages inside the residency session as
  well, so layer 3 draws only pages in the frustum.
- **Statistics.** Report `pagesTotal`, `pagesFrustum`, `pagesOccluded`,
  `pagesDrawn` per frame so the bench can show what each cull removed.

### Non-goals

- Hierarchical Z or GPU occlusion queries. The page BFS is CPU-side and
  deterministic; that is the point for parity testing.
- Changing the offline render path.

### Success criteria

- On `000001` color with the camera at 4x zoom into a corner, pages drawn
  drop below 30% of pages total, and the image through the culled path is
  byte-identical to the unculled path at the same camera.
- On the auto-fit camera the culled path draws every page (the whole scene
  is visible) and costs no more than 2% extra CPU.

## Layer 3: Residency on the compact arena

### Scope

- Rewrite `PageResidencySession` to encode pages as `CompactQuad` with the
  same `compact::qualify` rule, into **one shared arena buffer** split into
  fixed-size slots, not one buffer per page. A page occupies one slot per
  face group; slot size is the maximum page quad count (16^3 x 6 / 2
  worst case, capped) x 32 bytes.
- Draw with one `set_vertex_buffer` per frame and per-page instance ranges
  inside the arena. The draw count is `visible pages x visible face
  groups` with no buffer rebinding; that alone should remove most of the
  0.6 s.
- **Async page build.** Page meshing runs on a worker thread and uploads
  land at frame start, so a page miss does not stall the frame. Budget
  `pages_per_frame` as today.
- Use layer 2's occlusion BFS in `desired_pages` so occluded pages are
  never requested.
- Translucent pages stay on the CPU-sorted path for now; layer 1's compact
  WBOIT is separate and composes later.

### Non-goals

- Per-page multi-draw. The arena removes the rebinding; multi-draw is a
  follow-up if draw count itself is the limit after that.
- Entity pages. Same fallback rule as the arena.

### Success criteria

- `000001` color at 720p with a 512 MB page budget and 4x zoom renders at
  p50 under 50 ms/frame once pages are resident, with no page missing
  from the frustum on a static camera.
- `gpu_page_residency_matches_the_full_mesh` still passes byte-identically
  on `four_page_scene`.
- The arena never rebinds a vertex buffer mid-frame; the bench reports
  `set_vertex_buffer` count per frame as 1.

## Commands

```bash
cargo build -p blockscope-render --features gpu
cargo test -p blockscope-render --features gpu --test gpu
cargo run --release -p blockscope-cli --features gpu --example frame_session_bench -- \
  fixtures/private/000001.litematic --width 1280 --height 720 --frames 12
cargo run --release -p blockscope-cli --features gpu --example page_residency_bench -- \
  fixtures/private/000001.litematic
cargo fmt --all --check
cargo clippy --workspace --all-targets --features blockscope-render/gpu,blockscope-cli/gpu -- -D warnings
```

## Boundaries

- Always: offline `render`, `animate`, `serve` defaults unchanged; a
  parity test for every cull and every residency change; a commit per
  slice; numbers recorded with the measurement method.
- Never: copy Sodium code; change the image at a given camera; claim a
  frame rate without the bench output that produced it.

## Open Questions

- Occlusion BFS needs the camera's page. When the camera is outside every
  page (auto-fit), the BFS starts from all pages on the frustum's near
  face; is that acceptable or should auto-fit skip occlusion entirely?
- Slot size for the residency arena: fixed worst-case (simple, wasteful)
  or per-page variable with a free list (compact, fragmentation)?
