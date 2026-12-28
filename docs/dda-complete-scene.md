# Complete-scene DDA candidate

Status: historical candidate evaluation, not a default-backend recommendation.
The source record does not identify a measurement date, source revision or host.

## Geometry and caller contract

The evaluated CLI prepared retained entity, item and sign-text geometry through
the existing entity pipeline. Blocks retained DDA grid and surface traversal.
Supplemental surfaces were projected once, binned in screen space and
intersected at each sample before the shared depth and transparency resolve.
The CLI reported `supplementalGeometry` in its JSON output.

The candidate retained the existing admission checks in the block-only
`DdaRenderer::new` entry point. Its `new_with_supplement` entry point accepted
caller-prepared pages and used the requested render bounds. Callers were
responsible for supplying all required supplemental geometry and matching
texture IDs.

The extension reused the CLI's entity, item, text, resource-resolution and
fallback preparation. Font and client texture assets remained caller supplied.
Pipeline reuse did not by itself establish output equivalence to the CPU backend.

## Local verification

Focused CLI cases covered retained records, modern and legacy sign glyphs,
backend reporting and invalid option combinations. A sample-level test covered
supplemental geometry in front of and behind a solid block, plus translucent
composition.

All 20 local benchmark inputs produced PNGs. Fourteen matched the CPU reference
RGBA exactly. Six retained color differences with identical alpha; the record
does not attribute those differences to individual surfaces. These are local
observations, not a general fidelity guarantee.

The all-entity stress case used about 3,769 MiB peak working set, versus about
2,101 MiB on the CPU baseline. Supplemental page geometry and projected records
could coexist. The evaluation did not justify changing defaults: memory use
and independent scene fidelity remained unresolved.

Private inputs, client assets, measurement files, binaries and rendered images
are not distributed with this report.
