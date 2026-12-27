use blockscope_material::{ItemDisplayContext, ItemTransform};

/// A row-major affine transform applied to item model points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    pub(crate) matrix: [[f32; 4]; 4],
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform {
    pub const IDENTITY: Self = Self {
        matrix: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
    };

    pub fn from_display(transform: Option<ItemTransform>, context: ItemDisplayContext) -> Self {
        let transform = transform.unwrap_or(ItemTransform::IDENTITY);
        let left_hand = matches!(
            context,
            ItemDisplayContext::ThirdPersonLeftHand | ItemDisplayContext::FirstPersonLeftHand
        );
        let translation = if left_hand {
            [
                -transform.translation[0] / 16.0,
                transform.translation[1] / 16.0,
                transform.translation[2] / 16.0,
            ]
        } else {
            transform.translation.map(|value| value / 16.0)
        };
        let rotation = if left_hand {
            [
                transform.rotation[0],
                -transform.rotation[1],
                -transform.rotation[2],
            ]
        } else {
            transform.rotation
        };

        // Item models are authored in 0..16 model units. Normalize them,
        // center them, then apply the display translation, rotation and scale.
        Self::scale([1.0 / 16.0; 3])
            .then(Self::translate([-0.5; 3]))
            .then(Self::scale(transform.scale))
            .then(Self::rotate_xyz(rotation))
            .then(Self::translate(translation))
    }

    /// Vanilla's `Transformation.getMatrix()` is `T * L * R * S`, so a point is
    /// scaled first, then rotated right, then left, then translated. This
    /// matches `block-display` composition in `entity-mesh/src/display.rs`.
    pub fn from_spec(spec: &crate::special::TransformSpec) -> Self {
        Self::scale(spec.scale)
            .then(Self::quaternion(spec.right_rotation))
            .then(Self::quaternion(spec.left_rotation))
            .then(Self::translate(spec.translation))
    }

    pub fn then(self, after: Self) -> Self {
        after.multiply(self)
    }

    pub fn apply_point(self, point: [f32; 3]) -> [f32; 3] {
        let x = point[0];
        let y = point[1];
        let z = point[2];
        [
            self.matrix[0][0] * x
                + self.matrix[0][1] * y
                + self.matrix[0][2] * z
                + self.matrix[0][3],
            self.matrix[1][0] * x
                + self.matrix[1][1] * y
                + self.matrix[1][2] * z
                + self.matrix[1][3],
            self.matrix[2][0] * x
                + self.matrix[2][1] * y
                + self.matrix[2][2] * z
                + self.matrix[2][3],
        ]
    }

    pub fn apply_vector(self, vector: [f32; 3]) -> [f32; 3] {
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

    fn multiply(self, other: Self) -> Self {
        let mut matrix = [[0.0f32; 4]; 4];
        for (row, result) in matrix.iter_mut().enumerate() {
            for (column, value) in result.iter_mut().enumerate() {
                *value = (0..4)
                    .map(|index| self.matrix[row][index] * other.matrix[index][column])
                    .sum();
            }
        }
        Self { matrix }
    }

    pub(crate) fn translate(translation: [f32; 3]) -> Self {
        let mut matrix = Self::IDENTITY.matrix;
        matrix[0][3] = translation[0];
        matrix[1][3] = translation[1];
        matrix[2][3] = translation[2];
        Self { matrix }
    }

    pub(crate) fn scale(scale: [f32; 3]) -> Self {
        let mut matrix = Self::IDENTITY.matrix;
        matrix[0][0] = scale[0];
        matrix[1][1] = scale[1];
        matrix[2][2] = scale[2];
        Self { matrix }
    }

    pub(crate) fn rotate_xyz(rotation: [f32; 3]) -> Self {
        // ItemTransform uses Quaternion.rotationXYZ: points rotate Z, Y, X.
        Self::rotate_z(rotation[2])
            .then(Self::rotate_y(rotation[1]))
            .then(Self::rotate_x(rotation[0]))
    }

    pub(crate) fn rotate_x(degrees: f32) -> Self {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let mut matrix = Self::IDENTITY.matrix;
        matrix[1][1] = cos;
        matrix[1][2] = -sin;
        matrix[2][1] = sin;
        matrix[2][2] = cos;
        Self { matrix }
    }

    pub(crate) fn rotate_y(degrees: f32) -> Self {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let mut matrix = Self::IDENTITY.matrix;
        matrix[0][0] = cos;
        matrix[0][2] = sin;
        matrix[2][0] = -sin;
        matrix[2][2] = cos;
        Self { matrix }
    }

    pub(crate) fn rotate_z(degrees: f32) -> Self {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let mut matrix = Self::IDENTITY.matrix;
        matrix[0][0] = cos;
        matrix[0][1] = -sin;
        matrix[1][0] = sin;
        matrix[1][1] = cos;
        Self { matrix }
    }

    fn quaternion(quaternion: [f32; 4]) -> Self {
        let [x, y, z, w] = quaternion;
        let length = (x * x + y * y + z * z + w * w).sqrt();
        if length <= f32::EPSILON {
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
}

#[cfg(test)]
mod tests {
    use super::Transform;
    use crate::special::TransformSpec;
    use blockscope_material::{ItemDisplayContext, ItemTransform};

    #[test]
    fn display_translation_places_the_scaled_rotated_item_for_both_hands() {
        let display = ItemTransform {
            translation: [4.0, 8.0, 12.0],
            rotation: [90.0, 0.0, 90.0],
            scale: [2.0, 3.0, 4.0],
        };
        for (context, center, point) in [
            (
                ItemDisplayContext::ThirdPersonRightHand,
                [0.25, 0.5, 0.75],
                [0.25, 0.5, 1.75],
            ),
            (
                ItemDisplayContext::ThirdPersonLeftHand,
                [-0.25, 0.5, 0.75],
                [-0.25, 0.5, -0.25],
            ),
        ] {
            let transform = Transform::from_display(Some(display), context);
            assert_near(transform.apply_point([8.0; 3]), center);
            // Quaternion.rotationXYZ applies Z before X: scaled +X becomes +/-Z.
            assert_near(transform.apply_point([16.0, 8.0, 8.0]), point);
        }
    }

    fn assert_near(actual: [f32; 3], expected: [f32; 3]) {
        for axis in 0..3 {
            assert!(
                (actual[axis] - expected[axis]).abs() < 1e-5,
                "axis {axis}: {actual:?} != {expected:?}"
            );
        }
    }

    fn quaternion_z(degrees: f32) -> [f32; 4] {
        let half = degrees.to_radians() / 2.0;
        [0.0, 0.0, half.sin(), half.cos()]
    }

    fn quaternion_x(degrees: f32) -> [f32; 4] {
        let half = degrees.to_radians() / 2.0;
        [half.sin(), 0.0, 0.0, half.cos()]
    }

    #[test]
    fn spec_translation_is_applied_after_scale() {
        // Vanilla's Transformation matrix is T * L * R * S, so the translation
        // places the scaled model instead of being scaled itself.
        let spec = TransformSpec {
            scale: [2.0, 2.0, 2.0],
            translation: [1.0, 3.0, -2.0],
            ..TransformSpec::default()
        };
        let transform = Transform::from_spec(&spec);

        assert_near(transform.apply_point([0.0, 0.0, 0.0]), [1.0, 3.0, -2.0]);
        assert_near(transform.apply_point([1.0, 0.0, 0.0]), [3.0, 3.0, -2.0]);
    }

    #[test]
    fn spec_applies_the_right_rotation_before_the_left_rotation() {
        // With a right X rotation and a left Z rotation, the X axis first stays
        // on X (X rotation) and then moves to Y (Z rotation). The swapped order
        // would send it to Z.
        let spec = TransformSpec {
            left_rotation: quaternion_z(90.0),
            right_rotation: quaternion_x(90.0),
            ..TransformSpec::default()
        };
        let transform = Transform::from_spec(&spec);

        assert_near(transform.apply_point([1.0, 0.0, 0.0]), [0.0, 1.0, 0.0]);
    }
}
