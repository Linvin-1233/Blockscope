# Complete-scene DDA candidate

The CLI prepares retained entity, item, and sign-text geometry through the existing entity pipeline. Blocks keep the DDA grid and surface traversal. Supplemental surfaces are projected once, binned in screen space, and intersected at each sample before the shared depth and transparency resolve. The CLI reports supplementalGeometry in its JSON output.

The block-only DdaRenderer::new entry point retains its existing admission checks. The new new_with_supplement entry point accepts caller-prepared pages and uses the requested render bounds. Callers are responsible for supplying all required supplemental geometry and matching texture IDs.

The extension supports the same entity, item, text, resource-resolution, and fallback behavior as the existing CLI preparation. Font and client texture assets are caller supplied.

## Local verification

Focused CLI cases cover retained records, modern and legacy sign glyphs, backend reporting, and invalid option combinations. A sample-level test covers supplemental geometry in front of and behind a solid block and translucent composition.

All 20 local benchmark inputs produced PNGs. Fourteen matched the CPU reference RGBA exactly. Six retained color differences with identical alpha, which still require per-surface attribution. These are local observations, not a general fidelity guarantee.

The all-entity stress case used about 3,769 MiB peak working set, versus about 2,101 MiB on the CPU baseline. Supplemental page geometry and projected records can coexist. Further memory work and independent scene validation are required before changing defaults.

Private inputs, client assets, measurement files, binaries, and rendered images remain outside this PR.
