use blockscope_scene::Bounds;

pub(crate) fn grow_billboard_bounds(
    bounds: &mut Bounds,
    mode: super::FaceMode,
    quad: &super::EntityQuad,
) {
    let super::FaceMode::DisplayBillboard { pivot, .. } = mode else {
        return;
    };
    // A corner can sweep past the fixed pose as the camera turns.
    let radius = quad
        .positions
        .iter()
        .map(|p| (0..3).map(|a| (p[a] - pivot[a]).powi(2)).sum::<f64>())
        .fold(0., f64::max)
        .sqrt();
    grow_bounds(
        bounds,
        &[pivot.map(|x| x - radius), pivot.map(|x| x + radius)],
    );
}

pub(super) fn grow_bounds<const N: usize>(bounds: &mut Bounds, positions: &[[f64; 3]; N]) {
    for axis in 0..3 {
        let min = &mut bounds.min[axis];
        let max = &mut bounds.max_exclusive[axis];
        // Most glyphs lie inside the sign's existing bounds. Only compare
        // endpoints as floats when both integers are exactly representable.
        if *min < *max && *min >= -(1 << 53) && *max <= 1 << 53 {
            let span = *min as f64..=*max as f64;
            if positions.iter().all(|p| span.contains(&p[axis])) {
                continue;
            }
        }
        for p in positions {
            let value = p[axis];
            if !value.is_finite() {
                continue;
            }
            // Near i64's limits adjacent f64s are already integral.
            if (i64::MIN as f64..=i64::MAX as f64).contains(&value) {
                *min = (*min).min(value.floor() as i64);
                *max = (*max).max(value.ceil() as i64);
            }
            *max = (*max).max(min.saturating_add(1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_keep_sub_block_edges_and_inexact_integer_endpoints() {
        let large = (1_i64 << 53) + 3;
        let mut bounds = Bounds {
            min: [-large, -1, 0],
            max_exclusive: [large, 2, 1],
        };
        grow_bounds(
            &mut bounds,
            &[
                [-(large as f64), -1.0001, f64::NAN],
                [large as f64, 2.0001, f64::INFINITY],
                [0., 2., f64::MAX],
                [1., -1., f64::MIN],
            ],
        );
        assert_eq!(bounds.min, [-large - 1, -2, 0]);
        assert_eq!(bounds.max_exclusive, [large + 1, 3, 1]);
    }
}
