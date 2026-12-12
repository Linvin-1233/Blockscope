# CPU sample-grid rejection

Reject projected triangles whose stored screen-space bounds are provably separated from the internal sample grid before binning or temporary record generation. Supersampling is represented by the internal pixel grid. The rejection uses the coordinates the rasterizer reads, including compact f32 rounding.

A floating-point uncertainty margin keeps nearly collinear or boundary candidates on the existing rasterization path. Geometry statistics and the original f64 translucent sort keys are preserved. The optimization is shared by the table, streamed, and banded CPU paths.

## Local evidence

All 20 local CPU PNG pairs were byte-identical. The sum of per-case median elapsed times decreased from 25.973 seconds to 21.227 seconds, about 18.3 percent. Seventeen cases were faster. The median per-case reduction was about 3.1 percent.

On the dense catalog case, elapsed time decreased from 9.66 to 5.95 seconds and peak working set from 424.67 to 249.01 MiB. These results use 128 pixels square, supersampling one, four threads, and built-in colors. High-resolution client-material throughput remains a separate measurement.

Focused cases preserve sample-center boundaries, supersampling behavior, and edges that round onto a sample center in f32. Private corpus inputs and generated evidence are excluded from this PR.
