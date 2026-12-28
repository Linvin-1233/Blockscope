# CPU sample-grid rejection

Status: historical local optimization comparison. The source record does not
identify a measurement date, source revision or host; the results below apply
to the compared implementations and inputs, not an identified release.

## Rejection rule

The evaluated implementation rejected projected triangles before binning or
temporary record generation when their stored screen-space bounds were provably
separated from the internal sample grid. Supersampling was represented by that
grid. The rejection used the coordinates read by the rasterizer, including
compact f32 rounding.

A floating-point uncertainty margin retained nearly collinear and boundary
candidates on the existing rasterization path. The implementation preserved
geometry statistics and the original f64 translucent sort keys. The table,
streamed and banded CPU paths shared the optimization.

## Local evidence

All 20 local CPU PNG pairs were byte-identical. The sum of per-case median
elapsed times decreased from 25.973 seconds to 21.227 seconds, about 18.3
percent. Seventeen cases were faster. The median per-case reduction was about
3.1 percent. The sum describes this corpus, not a representative per-render
speedup.

On the dense catalog case, elapsed time decreased from 9.66 to 5.95 seconds and
peak working set from 424.67 to 249.01 MiB. These results used 128 pixels square,
supersampling one, four threads and built-in colors. They do not establish
high-resolution client-material throughput.

Focused cases covered sample-center boundaries, supersampling behavior and
edges that round onto a sample center in f32. Image equality applies to the
captured cases; it is not an exhaustive fidelity proof. Private corpus inputs
and generated evidence are not distributed with this report.
