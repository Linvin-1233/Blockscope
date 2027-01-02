//! Small geometry helpers shared by projection, binning, and tile rasterization.
pub(super) fn bounds(points: &[[f64; 3]; 3]) -> [f64; 4] {
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;

    for point in points {
        min_x = min_x.min(point[0]);
        max_x = max_x.max(point[0]);
        min_y = min_y.min(point[1]);
        max_y = max_y.max(point[1]);
    }

    [min_x, min_y, max_x, max_y]
}

/// Positive only when the closed interval fits strictly between two pixel centers.
fn sample_gap(min: f64, max: f64) -> f64 {
    if max - min >= 1.0 {
        return 0.0;
    }
    let next = (min - 0.5).ceil() + 0.5;
    (next - max).min(min - (next - 1.0))
}

/// A conservative rejection on the internal (supersampled) pixel grid.
/// Use the coordinates the tile will read, including any f32 rounding.
pub(super) fn misses_sample_grid(points: &[[f64; 3]; 3], bbox: [f64; 4]) -> bool {
    misses_grid(bbox, 2., || edge(points[0], points[1], points[2]).abs())
}

/// Both triangles share a bin. Use the smaller area so a poorly conditioned
/// triangle keeps the entire quad, including any hits along the diagonal.
pub(crate) fn quad_misses_sample_grid(
    points: &[[f64; 3]; 4],
    bbox: [f64; 4],
    tile_size: usize,
) -> bool {
    // A bin can test points up to a tile beyond either edge of the box.
    misses_grid(bbox, 2. * tile_size as f64, || {
        let [a, b, c, d] = *points;
        edge(a, b, c).abs().min(edge(a, c, d).abs())
    })
}

fn misses_grid(bbox: [f64; 4], margin: f64, area: impl FnOnce() -> f64) -> bool {
    let [xmin, ymin, xmax, ymax] = bbox;
    let gap = sample_gap(xmin, xmax).max(sample_gap(ymin, ymax));
    if gap <= 0.0 {
        return false;
    }
    exceeds_edge_error(bbox, margin, area(), gap)
}

fn exceeds_edge_error(
    [xmin, ymin, xmax, ymax]: [f64; 4],
    margin: f64,
    area: f64,
    gap: f64,
) -> bool {
    // A nearly collinear triangle can pass a floating-point edge test just
    // outside its mathematical box. In the tile's floor/ceil scan window an
    // edge determinant has O(eps * span²) absolute error. Dividing by the
    // area gives the barycentric error; one further span bounds its position
    // error. Leave uncertain candidates to the layer's edge tests.
    let span = (xmax - xmin).max(ymax - ymin) + margin;
    area.is_finite() && gap * area > 64.0 * f64::EPSILON * span * span * span
}

// Samples are at i + 0.5. After clipping to nonnegative tile coordinates,
// truncating these shifted bounds keeps a quarter pixel of slack on each side.
// Retain the full scan window if edge roundoff could consume that slack.
pub(super) fn sample_bounds(points: &[[f64; 3]; 3], area: f64) -> [i32; 4] {
    sample_rect(bounds(points), area)
}

#[inline]
pub(super) fn sample_rect(bbox @ [x0, y0, x1, y1]: [f64; 4], area: f64) -> [i32; 4] {
    if exceeds_edge_error(bbox, 2.0, area.abs(), 0.25) {
        [
            (x0 + 0.25) as i32,
            (y0 + 0.25) as i32,
            (x1 - 0.25) as i32,
            (y1 - 0.25) as i32,
        ]
    } else {
        [
            x0.floor() as i32,
            y0.floor() as i32,
            x1.ceil() as i32,
            y1.ceil() as i32,
        ]
    }
}

pub(crate) fn quad_bounds(points: &[[f64; 3]; 4]) -> [f64; 4] {
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;

    for point in points {
        min_x = min_x.min(point[0]);
        max_x = max_x.max(point[0]);
        min_y = min_y.min(point[1]);
        max_y = max_y.max(point[1]);
    }

    [min_x, min_y, max_x, max_y]
}

pub(super) fn edge(a: [f64; 3], b: [f64; 3], point: [f64; 3]) -> f64 {
    (b[0] - a[0]) * (point[1] - a[1]) - (b[1] - a[1]) * (point[0] - a[0])
}

pub(crate) fn open_edges([a, b, c]: [[f64; 3]; 3], positive: bool) -> [bool; 3] {
    [(b, c), (c, a), (a, b)].map(|(u, v)| open_edge(u, v, positive))
}

#[inline]
pub(crate) fn on_open_edge(w: [f64; 3], open: [bool; 3]) -> bool {
    ((w[0] == 0.) & open[0]) | ((w[1] == 0.) & open[1]) | ((w[2] == 0.) & open[2])
}

fn open_edge(a: [f64; 3], b: [f64; 3], positive: bool) -> bool {
    if positive {
        a[1] < b[1] || (a[1] == b[1] && a[0] > b[0])
    } else {
        b[1] < a[1] || (b[1] == a[1] && b[0] > a[0])
    }
}

pub(super) fn dot3(left: [f64; 3], right: [f64; 3]) -> f64 {
    left[0] * right[0] + left[1] * right[1] + left[2] * right[2]
}

pub(super) fn to_u8(value: f32) -> u8 {
    // Keep the original f32 product. Widen before adding half so even
    // the f32 immediately below 0.5 truncates to zero.
    (f64::from(value.clamp(0.0, 1.0) * 255.0) + 0.5) as u8
}

#[test]
fn byte_conversion_preserves_half_steps() {
    for byte in 0u8..255 {
        let half = (f32::from(byte) + 0.5) / 255.0;
        for value in [half.next_down(), half, half.next_up()] {
            assert_eq!(to_u8(value), (value * 255.0).round() as u8, "{value}");
        }
    }
}
