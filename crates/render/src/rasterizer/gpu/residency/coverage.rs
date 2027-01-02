use crate::camera::GpuCamera;
use blockscope_scene::Bounds;

// A projected box lies between parallel lines along each projected edge.
// Intersect those strips with the viewport before dispatching rays. This
// also bounds a long diagonal whose projected corners are all off screen.
pub(super) fn clip(
    camera: &GpuCamera,
    bounds: Bounds,
    origin: [i32; 3],
    cell_size: u32,
    details: bool,
    tiled: bool,
) -> Option<([u32; 2], [u32; 2])> {
    let screen = [camera.size[0], camera.size[1]].map(f64::from);
    let scale = f64::from(camera.right[3]);
    let axis = |i: usize| [f64::from(camera.right[i]), -f64::from(camera.up[i])];
    let mut center = screen.map(|n| n * 0.5);
    let mut edges = [[0.; 2]; 3];
    for (i, length) in bounds.size().into_iter().enumerate() {
        // The last overview cell extends past a partial edge of the scene.
        let half = length.next_multiple_of(u64::from(cell_size)) as f64 * 0.5;
        let delta =
            (bounds.min[i] - i64::from(origin[i])) as f64 + half - f64::from(camera.center[i]);
        // Prepared geometry already includes overhangs. A block grid alone
        // needs the model halo as well as shader-relative rounding slack.
        let halo = if details { 0. } else { 1. };
        let radius = half + halo + (delta.abs() + half + 1.) * 0.00001;
        for (j, component) in axis(i).into_iter().enumerate() {
            center[j] += component * delta * scale;
            edges[i][j] = component * radius * scale;
        }
    }
    let mut lo = [0_f64; 2];
    let mut hi = screen;
    for n in [[1., 0.], [0., 1.]]
        .into_iter()
        .chain(edges.map(|[x, y]| [-y, x]))
    {
        let radius: f64 = edges
            .iter()
            .map(|e| (n[0] * e[0] + n[1] * e[1]).abs())
            .sum();
        for i in 0..2 {
            if n[i] == 0. {
                continue;
            }
            let j = 1 - i;
            let slope = n[j] / n[i];
            let a = center[i] + slope * center[j];
            let b = a - slope * screen[j];
            let margin = radius / n[i].abs() + 2.;
            lo[i] = lo[i].max(a.min(b) - margin);
            hi[i] = hi[i].min(a.max(b) + margin);
        }
    }
    // Keep one invocation for the completion tag even for a fully panned view.
    // Align outwards so the lanes of an 8x8 group read one candidate
    // list rather than up to four. Keep the original far edge.
    let align = if tiled { 8 } else { 1 };
    let start = std::array::from_fn(|i| (lo[i] as u32).min(screen[i] as u32 - 1) / align * align);
    let size = std::array::from_fn(|i| (hi[i].ceil() as u32).saturating_sub(start[i]).max(1));
    // Clearing the target costs bandwidth; skip it for broadly occupied views.
    let cost = if details { 1. } else { 2. };
    (cost * f64::from(size[0]) * f64::from(size[1]) < screen[0] * screen[1])
        .then_some((start, size))
}
