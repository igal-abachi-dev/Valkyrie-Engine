use super::{Mat3, Quat, Vec3, Vec4};
use std::ops::Mul;

/// A 4 by 4 matrix, column by column: turns, sizes, moves and projections.
///
/// ```
/// use valkyrie_core::{Mat4, Vec3};
///
/// let moved = Mat4::from_translation(Vec3::Y).transform_point3(Vec3::X);
/// assert_eq!(moved, Vec3::new(1.0, 1.0, 0.0));
/// ```
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct Mat4 {
    /// The first column.
    pub x_axis: Vec4,
    /// The second column.
    pub y_axis: Vec4,
    /// The third column.
    pub z_axis: Vec4,
    /// The fourth column: where the origin goes.
    pub w_axis: Vec4,
}

impl Mat4 {
    /// All zero.
    ///
    /// ```
    /// use valkyrie_core::{Mat4, Vec4};
    /// assert_eq!(Mat4::ZERO * Vec4::ONE, Vec4::ZERO);
    /// ```
    pub const ZERO: Mat4 = Mat4::from_cols(Vec4::ZERO, Vec4::ZERO, Vec4::ZERO, Vec4::ZERO);
    /// Changes nothing.
    ///
    /// ```
    /// use valkyrie_core::{Mat4, Vec4};
    /// assert_eq!(Mat4::IDENTITY * Vec4::ONE, Vec4::ONE);
    /// ```
    pub const IDENTITY: Mat4 = Mat4::from_cols(Vec4::X, Vec4::Y, Vec4::Z, Vec4::W);

    /// From its columns.
    ///
    /// ```
    /// use valkyrie_core::{Mat4, Vec4};
    /// assert_eq!(Mat4::from_cols(Vec4::X, Vec4::Y, Vec4::Z, Vec4::W), Mat4::IDENTITY);
    /// ```
    #[must_use]
    pub const fn from_cols(x_axis: Vec4, y_axis: Vec4, z_axis: Vec4, w_axis: Vec4) -> Self {
        Mat4 { x_axis, y_axis, z_axis, w_axis }
    }

    /// From sixteen numbers, column by column.
    ///
    /// ```
    /// use valkyrie_core::Mat4;
    /// assert_eq!(Mat4::from_cols_array(Mat4::IDENTITY.to_cols_array()), Mat4::IDENTITY);
    /// ```
    #[must_use]
    pub fn from_cols_array(m: [f32; 16]) -> Self {
        let col = |i: usize| Vec4::new(m[i], m[i + 1], m[i + 2], m[i + 3]);
        Mat4::from_cols(col(0), col(4), col(8), col(12))
    }

    /// As sixteen numbers, column by column.
    ///
    /// ```
    /// assert_eq!(valkyrie_core::Mat4::IDENTITY.to_cols_array()[15], 1.0);
    /// ```
    #[must_use]
    pub fn to_cols_array(self) -> [f32; 16] {
        let columns = [self.x_axis, self.y_axis, self.z_axis, self.w_axis];
        std::array::from_fn(|i| columns[i / 4][i % 4])
    }

    fn from_parts(m: Mat3, translation: Vec3) -> Self {
        Mat4::from_cols(m.x_axis.extend(0.0), m.y_axis.extend(0.0), m.z_axis.extend(0.0), translation.extend(1.0))
    }

    /// Moves by `t`.
    ///
    /// ```
    /// use valkyrie_core::{Mat4, Vec3};
    /// assert_eq!(Mat4::from_translation(Vec3::ONE).transform_point3(Vec3::ZERO), Vec3::ONE);
    /// ```
    #[must_use]
    pub fn from_translation(t: Vec3) -> Self {
        Mat4::from_parts(Mat3::IDENTITY, t)
    }

    /// Scales each axis.
    ///
    /// ```
    /// use valkyrie_core::{Mat4, Vec3};
    /// assert_eq!(Mat4::from_scale(Vec3::splat(2.0)).transform_point3(Vec3::ONE), Vec3::splat(2.0));
    /// ```
    #[must_use]
    pub fn from_scale(s: Vec3) -> Self {
        Mat4::from_parts(Mat3::from_diagonal(s), Vec3::ZERO)
    }

    /// Turns as the quaternion does.
    ///
    /// ```
    /// use valkyrie_core::{Mat4, Quat};
    /// assert_eq!(Mat4::from_quat(Quat::IDENTITY), Mat4::IDENTITY);
    /// ```
    #[must_use]
    pub fn from_quat(q: Quat) -> Self {
        Mat4::from_parts(Mat3::from_quat(q), Vec3::ZERO)
    }

    /// Turns, then moves.
    ///
    /// ```
    /// use valkyrie_core::{Mat4, Quat, Vec3};
    /// let m = Mat4::from_rotation_translation(Quat::IDENTITY, Vec3::Y);
    /// assert_eq!(m, Mat4::from_translation(Vec3::Y));
    /// ```
    #[must_use]
    pub fn from_rotation_translation(q: Quat, t: Vec3) -> Self {
        Mat4::from_parts(Mat3::from_quat(q), t)
    }

    /// Scales, then turns, then moves: what a transform does.
    ///
    /// ```
    /// use valkyrie_core::{Mat4, Quat, Vec3};
    /// let m = Mat4::from_scale_rotation_translation(Vec3::ONE, Quat::IDENTITY, Vec3::ZERO);
    /// assert_eq!(m, Mat4::IDENTITY);
    /// ```
    #[must_use]
    pub fn from_scale_rotation_translation(s: Vec3, q: Quat, t: Vec3) -> Self {
        let turn = Mat3::from_quat(q);
        Mat4::from_parts(Mat3::from_cols(turn.x_axis * s.x, turn.y_axis * s.y, turn.z_axis * s.z), t)
    }

    /// The view from `eye` looking along `direction`, right-handed: the camera looks to -z.
    ///
    /// ```
    /// use valkyrie_core::{Mat4, Vec3};
    /// assert_eq!(Mat4::look_to_rh(Vec3::ZERO, Vec3::NEG_Z, Vec3::Y), Mat4::IDENTITY);
    /// ```
    #[must_use]
    pub fn look_to_rh(eye: Vec3, direction: Vec3, up: Vec3) -> Self {
        let forward = direction.normalize();
        let side = forward.cross(up).normalize();
        let above = side.cross(forward);
        Mat4::from_cols(
            Vec4::new(side.x, above.x, -forward.x, 0.0),
            Vec4::new(side.y, above.y, -forward.y, 0.0),
            Vec4::new(side.z, above.z, -forward.z, 0.0),
            Vec4::new(-eye.dot(side), -eye.dot(above), eye.dot(forward), 1.0),
        )
    }

    /// The view from `eye` looking at `centre`, right-handed.
    ///
    /// ```
    /// use valkyrie_core::{Mat4, Vec3};
    /// let view = Mat4::look_at_rh(Vec3::Z, Vec3::ZERO, Vec3::Y);
    /// assert_eq!(view.transform_point3(Vec3::ZERO), Vec3::NEG_Z);
    /// ```
    #[must_use]
    pub fn look_at_rh(eye: Vec3, centre: Vec3, up: Vec3) -> Self {
        Mat4::look_to_rh(eye, centre - eye, up)
    }

    /// A perspective with depth 0 at `near` and 1 at `far`, as DirectX has it. `fov_y` is the
    /// angle from bottom to top in radians, `aspect` width over height.
    ///
    /// ```
    /// use valkyrie_core::{Mat4, Vec3};
    /// let p = Mat4::perspective_rh(1.0, 1.0, 1.0, 100.0);
    /// assert!(p.project_point3(Vec3::new(0.0, 0.0, -1.0)).z.abs() < 1e-6);
    /// ```
    #[must_use]
    pub fn perspective_rh(fov_y: f32, aspect: f32, near: f32, far: f32) -> Self {
        let height = (0.5 * fov_y).tan().recip();
        let range = far / (near - far);
        Mat4::from_cols(
            Vec4::X * (height / aspect),
            Vec4::Y * height,
            Vec4::new(0.0, 0.0, range, -1.0),
            Vec4::Z * (range * near),
        )
    }

    /// A perspective without a far end, with depth 1 at `near` falling to 0: the most precise
    /// use of a float depth buffer.
    ///
    /// ```
    /// use valkyrie_core::{Mat4, Vec3};
    /// let p = Mat4::perspective_infinite_reverse_rh(1.0, 1.0, 0.1);
    /// assert!((p.project_point3(Vec3::new(0.0, 0.0, -0.1)).z - 1.0).abs() < 1e-6);
    /// ```
    #[must_use]
    pub fn perspective_infinite_reverse_rh(fov_y: f32, aspect: f32, near: f32) -> Self {
        let height = (0.5 * fov_y).tan().recip();
        Mat4::from_cols(Vec4::X * (height / aspect), Vec4::Y * height, Vec4::new(0.0, 0.0, 0.0, -1.0), Vec4::Z * near)
    }

    /// A view without perspective, with depth 0 at `near` and 1 at `far`.
    ///
    /// ```
    /// use valkyrie_core::{Mat4, Vec3};
    /// let o = Mat4::orthographic_rh(-1.0, 1.0, -1.0, 1.0, 0.0, 1.0);
    /// assert_eq!(o.project_point3(Vec3::new(1.0, 1.0, -1.0)), Vec3::ONE);
    /// ```
    #[must_use]
    pub fn orthographic_rh(left: f32, right: f32, bottom: f32, top: f32, near: f32, far: f32) -> Self {
        let (width, height, depth) = ((right - left).recip(), (top - bottom).recip(), (near - far).recip());
        Mat4::from_cols(
            Vec4::X * (2.0 * width),
            Vec4::Y * (2.0 * height),
            Vec4::Z * depth,
            Vec4::new(-(left + right) * width, -(top + bottom) * height, depth * near, 1.0),
        )
    }

    /// A turn and size, without a move.
    ///
    /// ```
    /// use valkyrie_core::{Mat3, Mat4};
    /// assert_eq!(Mat4::from_mat3(Mat3::IDENTITY), Mat4::IDENTITY);
    /// ```
    #[must_use]
    pub fn from_mat3(m: Mat3) -> Self {
        Mat4::from_parts(m, Vec3::ZERO)
    }

    /// Size, turn and move, as [`Mat4::from_scale_rotation_translation`] takes them. A mirrored
    /// matrix gets a negative x size. The matrix must be neither sheared nor flat.
    ///
    /// ```
    /// use valkyrie_core::{Mat4, Vec3};
    /// let (size, _, at) = Mat4::from_translation(Vec3::ONE).to_scale_rotation_translation();
    /// assert_eq!((size, at), (Vec3::ONE, Vec3::ONE));
    /// ```
    #[must_use]
    pub fn to_scale_rotation_translation(self) -> (Vec3, Quat, Vec3) {
        let m = Mat3::from_mat4(self);
        let mirrored = 1.0f32.copysign(m.determinant());
        let size = Vec3::new(m.x_axis.length() * mirrored, m.y_axis.length(), m.z_axis.length());
        let turn = Mat3::from_cols(m.x_axis / size.x, m.y_axis / size.y, m.z_axis / size.z);
        (size, Quat::from_mat3(turn), self.w_axis.xyz())
    }

    /// Whether no number differs by more than `most`.
    ///
    /// ```
    /// use valkyrie_core::Mat4;
    /// assert!(Mat4::IDENTITY.abs_diff_eq(Mat4::IDENTITY, 0.0));
    /// ```
    #[must_use]
    pub fn abs_diff_eq(self, o: Self, most: f32) -> bool {
        self.to_cols_array().iter().zip(o.to_cols_array()).all(|(a, b)| (a - b).abs() <= most)
    }

    /// Where a point goes, for a matrix without projection.
    ///
    /// ```
    /// use valkyrie_core::{Mat4, Vec3};
    /// assert_eq!(Mat4::IDENTITY.transform_point3(Vec3::ONE), Vec3::ONE);
    /// ```
    #[must_use]
    pub fn transform_point3(self, p: Vec3) -> Vec3 {
        (self * p.extend(1.0)).truncate()
    }

    /// Where a direction goes: moving does not change it.
    ///
    /// ```
    /// use valkyrie_core::{Mat4, Vec3};
    /// assert_eq!(Mat4::from_translation(Vec3::ONE).transform_vector3(Vec3::X), Vec3::X);
    /// ```
    #[must_use]
    pub fn transform_vector3(self, v: Vec3) -> Vec3 {
        (self * v.extend(0.0)).truncate()
    }

    /// Where a point lands after a projection, divided by w.
    ///
    /// ```
    /// use valkyrie_core::{Mat4, Vec3};
    /// assert_eq!(Mat4::IDENTITY.project_point3(Vec3::ONE), Vec3::ONE);
    /// ```
    #[must_use]
    pub fn project_point3(self, p: Vec3) -> Vec3 {
        let q = self * p.extend(1.0);
        q.truncate() / q.w
    }

    /// Rows as columns.
    ///
    /// ```
    /// use valkyrie_core::Mat4;
    /// assert_eq!(Mat4::IDENTITY.transpose(), Mat4::IDENTITY);
    /// ```
    #[must_use]
    pub fn transpose(self) -> Self {
        let m = self.to_cols_array();
        Mat4::from_cols_array(std::array::from_fn(|i| m[(i % 4) * 4 + i / 4]))
    }

    /// The signed cofactors, as the inverse needs them.
    #[rustfmt::skip]
    fn cofactors(self) -> [f32; 16] {
        let m = self.to_cols_array();
        let pair = |a: usize, b: usize, c: usize, d: usize| m[a] * m[b] - m[c] * m[d];
        let (s0, s1, s2) = (pair(0, 5, 4, 1), pair(0, 6, 4, 2), pair(0, 7, 4, 3));
        let (s3, s4, s5) = (pair(1, 6, 5, 2), pair(1, 7, 5, 3), pair(2, 7, 6, 3));
        let (c5, c4, c3) = (pair(10, 15, 14, 11), pair(9, 15, 13, 11), pair(9, 14, 13, 10));
        let (c2, c1, c0) = (pair(8, 15, 12, 11), pair(8, 14, 12, 10), pair(8, 13, 12, 9));
        [
             m[5] * c5 - m[6] * c4 + m[7] * c3,  -m[1] * c5 + m[2] * c4 - m[3] * c3,
             m[13] * s5 - m[14] * s4 + m[15] * s3, -m[9] * s5 + m[10] * s4 - m[11] * s3,
            -m[4] * c5 + m[6] * c2 - m[7] * c1,   m[0] * c5 - m[2] * c2 + m[3] * c1,
            -m[12] * s5 + m[14] * s2 - m[15] * s1, m[8] * s5 - m[10] * s2 + m[11] * s1,
             m[4] * c4 - m[5] * c2 + m[7] * c0,  -m[0] * c4 + m[1] * c2 - m[3] * c0,
             m[12] * s4 - m[13] * s2 + m[15] * s0, -m[8] * s4 + m[9] * s2 - m[11] * s0,
            -m[4] * c3 + m[5] * c1 - m[6] * c0,   m[0] * c3 - m[1] * c1 + m[2] * c0,
            -m[12] * s3 + m[13] * s1 - m[14] * s0, m[8] * s3 - m[9] * s1 + m[10] * s0,
        ]
    }

    /// How much volumes grow; 0 when it cannot be undone.
    ///
    /// ```
    /// assert_eq!(valkyrie_core::Mat4::IDENTITY.determinant(), 1.0);
    /// ```
    #[must_use]
    pub fn determinant(self) -> f32 {
        let (m, c) = (self.to_cols_array(), self.cofactors());
        m[0] * c[0] + m[1] * c[4] + m[2] * c[8] + m[3] * c[12]
    }

    /// Undoes it. Not finite when the determinant is 0.
    ///
    /// ```
    /// use valkyrie_core::{Mat4, Vec3};
    /// let m = Mat4::from_translation(Vec3::ONE);
    /// assert_eq!(m.inverse(), Mat4::from_translation(-Vec3::ONE));
    /// ```
    #[must_use]
    pub fn inverse(self) -> Self {
        let scale = self.determinant().recip();
        Mat4::from_cols_array(self.cofactors().map(|c| c * scale))
    }
}

impl Mul<Vec4> for Mat4 {
    type Output = Vec4;
    fn mul(self, v: Vec4) -> Vec4 {
        self.x_axis * v.x + self.y_axis * v.y + self.z_axis * v.z + self.w_axis * v.w
    }
}

impl Mul for Mat4 {
    type Output = Mat4;
    fn mul(self, o: Mat4) -> Mat4 {
        Mat4::from_cols(self * o.x_axis, self * o.y_axis, self * o.z_axis, self * o.w_axis)
    }
}
