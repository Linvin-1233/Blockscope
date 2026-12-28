use super::{NO_TEXTURE, RenderLayer, RenderStatistics, bounds, misses_sample_grid};

pub(super) const TRIANGLES: [[usize; 3]; 2] = [[0, 1, 2], [0, 2, 3]];

pub(super) enum Coverage {
    Solid,
    Translucent([bool; 2]),
}

/// The two triangles of a solid share a single retained record. If the first
/// spans a pixel on both axes its sample gaps are zero, so neither triangle's
/// bounds are needed. Both boxes are valid: the shared vertex A contributed a
/// non-NaN coordinate on each axis. A short diagonal alone proves nothing.
#[inline]
fn spans_pixel([a, b, c, _]: &[[f64; 3]; 4]) -> bool {
    let wide =
        |axis: usize| ((b[axis] - a[axis]).abs() >= 1.0) | ((c[axis] - a[axis]).abs() >= 1.0);
    wide(0) && wide(1)
}

#[inline]
pub(super) fn classify(
    points: &[[f64; 3]; 4],
    layer: RenderLayer,
    texture: u16,
    stats: &mut RenderStatistics,
) -> Option<Coverage> {
    let (count, coverage) = if layer != RenderLayer::Translucent && spans_pixel(points) {
        (2, Some(Coverage::Solid))
    } else {
        let mut count = 0;
        let keep = TRIANGLES.map(|indices| {
            let triangle = indices.map(|i| points[i]);
            let bbox = bounds(&triangle);
            if bbox[0] > bbox[2] || bbox[1] > bbox[3] {
                return false;
            }
            // Statistics include projected triangles that miss all sample centers.
            count += 1;
            !misses_sample_grid(&triangle, bbox)
        });
        let coverage = if !keep[0] && !keep[1] {
            None
        } else if layer == RenderLayer::Translucent {
            Some(Coverage::Translucent(keep))
        } else {
            Some(Coverage::Solid)
        };
        (count, coverage)
    };
    match layer {
        RenderLayer::Opaque => stats.opaque_triangles += count,
        RenderLayer::Cutout => stats.cutout_triangles += count,
        RenderLayer::Translucent => stats.translucent_triangles += count,
    }
    if texture != NO_TEXTURE {
        stats.textured_triangles += count;
    }
    stats.triangles += count;
    coverage
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wide_box_can_contain_two_slivers_between_sample_centers() {
        let points = [
            [0.125, 0.125, 0.0],
            [1.5, 0.125, 0.0],
            [0.25, 0.25, 0.0],
            [0.125, 1.5, 0.0],
        ];
        let mut stats = RenderStatistics::default();
        assert!(classify(&points, RenderLayer::Cutout, 7, &mut stats).is_none());
        assert_eq!((stats.cutout_triangles, stats.textured_triangles), (2, 2));
    }

    #[test]
    fn only_solids_share_coverage_across_the_diagonal() {
        let mut points = [
            [0.125, 0.125, 0.0],
            [1.5, 1.5, 0.0],
            [0.125, 0.25, 0.0],
            [0.25, 0.125, 0.0],
        ];
        let mut stats = RenderStatistics::default();
        for expected in [[true, false], [false, true]] {
            assert!(matches!(
                classify(&points, RenderLayer::Opaque, NO_TEXTURE, &mut stats),
                Some(Coverage::Solid)
            ));
            assert!(matches!(
                classify(&points, RenderLayer::Translucent, NO_TEXTURE, &mut stats),
                Some(Coverage::Translucent(keep)) if keep == expected
            ));
            points.swap(1, 3);
        }
        assert_eq!(
            (stats.opaque_triangles, stats.translucent_triangles),
            (4, 4)
        );
    }
}
