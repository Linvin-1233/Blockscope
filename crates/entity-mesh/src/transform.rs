use blockscope_entity::TransformSpec;

/// Row-major 4x4 affine transform.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    matrix: [[f64; 4]; 4],
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform {
    pub(crate) fn from_display_matrix(values: [f64; 16]) -> Option<Self> {
        let mut transform = Self::IDENTITY;
        let (rows, _) = values.as_chunks::<4>();
        for (row, values_row) in transform.matrix[..3].iter_mut().zip(rows) {
            for (cell, value) in row.iter_mut().zip(values_row) {
                *cell = value / values[15];
            }
        }
        transform.is_finite().then_some(transform)
    }

    pub const IDENTITY: Self = Self {
        matrix: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
    };

    pub fn translation(translation: [f64; 3]) -> Self {
        let mut matrix = Self::IDENTITY.matrix;
        matrix[0][3] = translation[0];
        matrix[1][3] = translation[1];
        matrix[2][3] = translation[2];
        Self { matrix }
    }

    pub fn scale(scale: [f64; 3]) -> Self {
        let mut matrix = Self::IDENTITY.matrix;
        matrix[0][0] = scale[0];
        matrix[1][1] = scale[1];
        matrix[2][2] = scale[2];
        Self { matrix }
    }

    pub fn rotation_x(degrees: f64) -> Self {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let mut matrix = Self::IDENTITY.matrix;
        matrix[1][1] = cos;
        matrix[1][2] = -sin;
        matrix[2][1] = sin;
        matrix[2][2] = cos;
        Self { matrix }
    }

    pub fn rotation_y(degrees: f64) -> Self {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let mut matrix = Self::IDENTITY.matrix;
        matrix[0][0] = cos;
        matrix[0][2] = sin;
        matrix[2][0] = -sin;
        matrix[2][2] = cos;
        Self { matrix }
    }

    pub fn rotation_z(degrees: f64) -> Self {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let mut matrix = Self::IDENTITY.matrix;
        matrix[0][0] = cos;
        matrix[0][1] = -sin;
        matrix[1][0] = sin;
        matrix[1][1] = cos;
        Self { matrix }
    }

    /// Rotation order used by vanilla `PartPose`: Z, then Y, then X.
    pub fn rotation_xyz(rotation: [f64; 3]) -> Self {
        Self::rotation_x(rotation[0])
            .then(Self::rotation_y(rotation[1]))
            .then(Self::rotation_z(rotation[2]))
    }

    pub fn quaternion(quaternion: [f64; 4]) -> Self {
        let [x, y, z, w] = quaternion;
        let length = (x * x + y * y + z * z + w * w).sqrt();
        if !length.is_finite() || length <= f64::EPSILON {
            return Self::IDENTITY;
        }
        let (x, y, z, w) = (x / length, y / length, z / length, w / length);
        Self {
            matrix: [
                [
                    1.0 - 2.0 * (y * y + z * z),
                    2.0 * (x * y - z * w),
                    2.0 * (x * z + y * w),
                    0.0,
                ],
                [
                    2.0 * (x * y + z * w),
                    1.0 - 2.0 * (x * x + z * z),
                    2.0 * (y * z - x * w),
                    0.0,
                ],
                [
                    2.0 * (x * z - y * w),
                    2.0 * (y * z + x * w),
                    1.0 - 2.0 * (x * x + y * y),
                    0.0,
                ],
                [0.0, 0.0, 0.0, 1.0],
            ],
        }
    }

    /// Apply `self` first, then `after`.
    pub fn then(self, after: Self) -> Self {
        after.multiply(self)
    }

    pub fn apply_point(self, point: [f64; 3]) -> [f64; 3] {
        [
            self.matrix[0][0] * point[0]
                + self.matrix[0][1] * point[1]
                + self.matrix[0][2] * point[2]
                + self.matrix[0][3],
            self.matrix[1][0] * point[0]
                + self.matrix[1][1] * point[1]
                + self.matrix[1][2] * point[2]
                + self.matrix[1][3],
            self.matrix[2][0] * point[0]
                + self.matrix[2][1] * point[1]
                + self.matrix[2][2] * point[2]
                + self.matrix[2][3],
        ]
    }

    pub fn apply_vector(self, vector: [f64; 3]) -> [f64; 3] {
        [
            self.matrix[0][0] * vector[0]
                + self.matrix[0][1] * vector[1]
                + self.matrix[0][2] * vector[2],
            self.matrix[1][0] * vector[0]
                + self.matrix[1][1] * vector[1]
                + self.matrix[1][2] * vector[2],
            self.matrix[2][0] * vector[0]
                + self.matrix[2][1] * vector[1]
                + self.matrix[2][2] * vector[2],
        ]
    }

    pub fn is_identity(self) -> bool {
        self == Self::IDENTITY
    }

    pub fn is_finite(self) -> bool {
        self.matrix
            .iter()
            .all(|row| row.iter().all(|value| value.is_finite()))
    }

    /// Convert an attachment `TransformSpec`. Translation is in model units.
    pub fn from_model_spec(spec: &TransformSpec) -> Self {
        let translation = spec.translation.map(|value| f64::from(value) / 16.0);
        let rotation = spec.rotation.map(f64::from);
        let scale = spec.scale.map(f64::from);
        Self::scale(scale)
            .then(Self::rotation_xyz(rotation))
            .then(Self::translation(translation))
    }

    /// Convert a `TransformSpec` with vanilla `PoseStack` matrix order.
    /// Points rotate, then translate, then scale, matching the renderer's
    /// `scale` -> `translate` -> `mulPose` calls. Translation is in model units.
    pub fn from_pose_stack_spec(spec: &TransformSpec) -> Self {
        let translation = spec.translation.map(|value| f64::from(value) / 16.0);
        let rotation = spec.rotation.map(f64::from);
        let scale = spec.scale.map(f64::from);
        Self::rotation_xyz(rotation)
            .then(Self::translation(translation))
            .then(Self::scale(scale))
    }

    fn multiply(self, other: Self) -> Self {
        let mut matrix = [[0.0f64; 4]; 4];
        for (row, result) in matrix.iter_mut().enumerate() {
            for (column, value) in result.iter_mut().enumerate() {
                *value = (0..4)
                    .map(|index| self.matrix[row][index] * other.matrix[index][column])
                    .sum();
            }
        }
        Self { matrix }
    }
}

#[cfg(test)]
mod tests {
    use super::Transform;

    fn close(actual: [f64; 3], expected: [f64; 3]) {
        for axis in 0..3 {
            assert!(
                (actual[axis] - expected[axis]).abs() < 1e-9,
                "axis {axis}: {actual:?} != {expected:?}"
            );
        }
    }

    #[test]
    fn then_applies_the_first_transform_first() {
        let transform = Transform::translation([1.0, 0.0, 0.0]).then(Transform::scale([2.0; 3]));
        close(transform.apply_point([0.0; 3]), [2.0, 0.0, 0.0]);
    }

    #[test]
    fn rotation_xyz_uses_z_then_y_then_x() {
        let transform = Transform::rotation_xyz([0.0, 90.0, 0.0]);
        close(transform.apply_point([0.0, 0.0, 1.0]), [1.0, 0.0, 0.0]);

        let transform = Transform::rotation_xyz([90.0, 0.0, 0.0]);
        close(transform.apply_point([0.0, 1.0, 0.0]), [0.0, 0.0, 1.0]);
    }

    #[test]
    fn quaternion_identity_and_quarter_turn() {
        close(
            Transform::quaternion([0.0, 0.0, 0.0, 1.0]).apply_point([1.0, 2.0, 3.0]),
            [1.0, 2.0, 3.0],
        );
        close(
            Transform::quaternion([
                0.0,
                std::f64::consts::FRAC_1_SQRT_2,
                0.0,
                std::f64::consts::FRAC_1_SQRT_2,
            ])
            .apply_point([0.0, 0.0, 1.0]),
            [1.0, 0.0, 0.0],
        );
    }

    #[test]
    fn apply_vector_ignores_translation() {
        let transform = Transform::translation([10.0, 20.0, 30.0]);
        close(transform.apply_vector([1.0, 2.0, 3.0]), [1.0, 2.0, 3.0]);
    }

    #[test]
    fn model_spec_translation_is_in_sixteenths() {
        let spec = blockscope_entity::TransformSpec {
            translation: [16.0, 0.0, 0.0],
            rotation: [0.0; 3],
            scale: [1.0; 3],
        };
        close(
            Transform::from_model_spec(&spec).apply_point([0.0; 3]),
            [1.0, 0.0, 0.0],
        );
    }
}
