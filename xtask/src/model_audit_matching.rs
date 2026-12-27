use super::{EPSILON, NormalizedBox, TargetBox, close3};

fn same_box(actual: &TargetBox, expected: &NormalizedBox) -> bool {
    close3(actual.from, expected.from)
        && close3(actual.to, expected.to)
        && (0..2).all(|axis| (actual.uv[axis] - expected.uv[axis]).abs() <= EPSILON)
        && (0..2).all(|axis| (actual.uv_scale[axis] - expected.uv_scale[axis]).abs() <= EPSILON)
        && actual.visible_faces == expected.visible_faces
        && (actual.inflate - expected.inflate).abs() <= EPSILON
        && actual.mirror == expected.mirror
}

pub(super) fn boxes_match(actual: &[TargetBox], expected: &[NormalizedBox]) -> bool {
    // Near-equal cubes can have overlapping candidates. Reassign an earlier
    // match rather than letting input order choose which cube remains unmatched.
    fn assign(
        index: usize,
        actual: &[TargetBox],
        expected: &[NormalizedBox],
        owners: &mut [Option<usize>],
        seen: &mut [bool],
    ) -> bool {
        for (candidate, wanted) in expected.iter().enumerate() {
            if seen[candidate] || !same_box(&actual[index], wanted) {
                continue;
            }
            seen[candidate] = true;
            if owners[candidate]
                .is_none_or(|previous| assign(previous, actual, expected, owners, seen))
            {
                owners[candidate] = Some(index);
                return true;
            }
        }
        false
    }
    if actual.len() != expected.len() {
        return false;
    }
    let mut owners = vec![None; expected.len()];
    (0..actual.len()).all(|index| {
        assign(
            index,
            actual,
            expected,
            &mut owners,
            &mut vec![false; expected.len()],
        )
    })
}
