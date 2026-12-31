use super::{Mat4, Quat, Vec3};
use std::ops::{Add, Mul, Sub};

/// A 3 by 3 matrix, column by column: turns and sizes, without moving.
///
/// ```
/// use valkyrie_core::{Mat3, Quat, Vec3};
///
/// let turn = Quat::from_rotation_y(1.0);
/// assert!((Mat3::from_quat(turn) * Vec3::X - turn * Vec3::X).length() < 1e-6);
/// ```
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct Mat3 {
    /// The first column.
    pub x_axis: Vec3,
    /// The second column.
    pub y_axis: Vec3,
    /// The third column.
    pub z_axis: Vec3,
}

impl Mat3 {
    /// All zero.
    ///
    /// ```
    /// use valkyrie_core::{Mat3, Vec3};
    /// assert_eq!(Mat3::ZERO * Vec3::ONE, Vec3::ZERO);
    /// ```
    pub const ZERO: Mat3 = Mat3::from_cols(Vec3::ZERO, Vec3::ZERO, Vec3::ZERO);
    /// Changes nothing.
    ///
    /// ```
    /// use valkyrie_core::{Mat3, Vec3};
    /// assert_eq!(Mat3::IDENTITY * Vec3::ONE, Vec3::ONE);
    /// ```
    pub const IDENTITY: Mat3 = Mat3::from_cols(Vec3::X, Vec3::Y, Vec3::Z);

    /// From its columns.
    ///
    /// ```
    /// use valkyrie_core::{Mat3, Vec3};
    /// assert_eq!(Mat3::from_cols(Vec3::X, Vec3::Y, Vec3::Z), Mat3::IDENTITY);
    /// ```
    #[must_use]
    pub const fn from_cols(x_axis: Vec3, y_axis: Vec3, z_axis: Vec3) -> Self {
        Mat3 { x_axis, y_axis, z_axis }
    }

    /// From nine numbers, column by column.
    ///
    /// ```
    /// use valkyrie_core::Mat3;
    /// assert_eq!(Mat3::from_cols_array(Mat3::IDENTITY.to_cols_array()), Mat3::IDENTITY);
    /// ```
    #[must_use]
    pub fn from_cols_array(m: [f32; 9]) -> Self {
        Mat3::from_cols(Vec3::new(m[0], m[1], m[2]), Vec3::new(m[3], m[4], m[5]), Vec3::new(m[6], m[7], m[8]))
    }

    /// As nine numbers, column by column.
    ///
    /// ```
    /// assert_eq!(valkyrie_core::Mat3::IDENTITY.to_cols_array()[4], 1.0);
    /// ```
    #[must_use]
    pub fn to_cols_array(self) -> [f32; 9] {
        let (a, b, c) = (self.x_axis, self.y_axis, self.z_axis);
        [a.x, a.y, a.z, b.x, b.y, b.z, c.x, c.y, c.z]
    }

    /// Scales each axis.
    ///
    /// ```
    /// use valkyrie_core::{Mat3, Vec3};
    /// assert_eq!(Mat3::from_diagonal(Vec3::splat(2.0)) * Vec3::ONE, Vec3::splat(2.0));
    /// ```
    #[must_use]
    pub fn from_diagonal(d: Vec3) -> Self {
        Mat3::from_cols(Vec3::X * d.x, Vec3::Y * d.y, Vec3::Z * d.z)
    }

    /// Turns as the quaternion does.
    ///
    /// ```
    /// use valkyrie_core::{Mat3, Quat};
    /// assert_eq!(Mat3::from_quat(Quat::IDENTITY), Mat3::IDENTITY);
    /// ```
    #[must_use]
    pub fn from_quat(q: Quat) -> Self {
        Mat3::from_cols(q * Vec3::X, q * Vec3::Y, q * Vec3::Z)
    }

    /// `angle` radians about `axis`, which must have length 1.
    ///
    /// ```
    /// use valkyrie_core::{Mat3, Vec3};
    /// assert!((Mat3::from_axis_angle(Vec3::Y, 1.0) * Vec3::Y - Vec3::Y).length() < 1e-6);
    /// ```
    #[must_use]
    pub fn from_axis_angle(axis: Vec3, angle: f32) -> Self {
        Mat3::from_quat(Quat::from_axis_angle(axis, angle))
    }

    /// `angle` radians about x.
    ///
    /// ```
    /// use valkyrie_core::{Mat3, Vec3};
    /// assert!((Mat3::from_rotation_x(1.0) * Vec3::X - Vec3::X).length() < 1e-6);
    /// ```
    #[must_use]
    pub fn from_rotation_x(angle: f32) -> Self {
        Mat3::from_axis_angle(Vec3::X, angle)
    }

    /// `angle` radians about y.
    ///
    /// ```
    /// use valkyrie_core::{Mat3, Vec3};
    /// assert!((Mat3::from_rotation_y(1.0) * Vec3::Y - Vec3::Y).length() < 1e-6);
    /// ```
    #[must_use]
    pub fn from_rotation_y(angle: f32) -> Self {
        Mat3::from_axis_angle(Vec3::Y, angle)
    }

    /// `angle` radians about z.
    ///
    /// ```
    /// use valkyrie_core::{Mat3, Vec3};
    /// assert!((Mat3::from_rotation_z(1.0) * Vec3::Z - Vec3::Z).length() < 1e-6);
    /// ```
    #[must_use]
    pub fn from_rotation_z(angle: f32) -> Self {
        Mat3::from_axis_angle(Vec3::Z, angle)
    }

    /// The turn and size of a 4 by 4 matrix, without its move.
    ///
    /// ```
    /// use valkyrie_core::{Mat3, Mat4, Vec3};
    /// assert_eq!(Mat3::from_mat4(Mat4::from_translation(Vec3::ONE)), Mat3::IDENTITY);
    /// ```
    #[must_use]
    pub fn from_mat4(m: Mat4) -> Self {
        Mat3::from_cols(m.x_axis.xyz(), m.y_axis.xyz(), m.z_axis.xyz())
    }

    /// Whether no number differs by more than `most`.
    ///
    /// ```
    /// use valkyrie_core::Mat3;
    /// assert!(Mat3::IDENTITY.abs_diff_eq(Mat3::IDENTITY, 0.0));
    /// ```
    #[must_use]
    pub fn abs_diff_eq(self, o: Self, most: f32) -> bool {
        (0..3).all(|i| self.col(i).abs_diff_eq(o.col(i), most))
    }

    /// Column 0, 1 or 2.
    ///
    /// ```
    /// use valkyrie_core::{Mat3, Vec3};
    /// assert_eq!(Mat3::IDENTITY.col(1), Vec3::Y);
    /// ```
    #[must_use]
    pub fn col(self, i: usize) -> Vec3 {
        [self.x_axis, self.y_axis, self.z_axis][i]
    }

    /// Row 0, 1 or 2.
    ///
    /// ```
    /// use valkyrie_core::{Mat3, Vec3};
    /// assert_eq!(Mat3::IDENTITY.row(2), Vec3::Z);
    /// ```
    #[must_use]
    pub fn row(self, i: usize) -> Vec3 {
        Vec3::new(self.x_axis[i], self.y_axis[i], self.z_axis[i])
    }

    /// Rows as columns: the turn back, for a rotation.
    ///
    /// ```
    /// use valkyrie_core::Mat3;
    /// assert_eq!(Mat3::IDENTITY.transpose(), Mat3::IDENTITY);
    /// ```
    #[must_use]
    pub fn transpose(self) -> Self {
        Mat3::from_cols(self.row(0), self.row(1), self.row(2))
    }

    /// How much volumes grow; 0 when it flattens and cannot be undone.
    ///
    /// ```
    /// assert_eq!(valkyrie_core::Mat3::IDENTITY.determinant(), 1.0);
    /// ```
    #[must_use]
    pub fn determinant(self) -> f32 {
        self.z_axis.dot(self.x_axis.cross(self.y_axis))
    }

    /// Undoes it. Not finite when the determinant is 0.
    ///
    /// ```
    /// use valkyrie_core::Mat3;
    /// assert_eq!(Mat3::IDENTITY.inverse(), Mat3::IDENTITY);
    /// ```
    #[must_use]
    pub fn inverse(self) -> Self {
        let (a, b, c) = (self.x_axis, self.y_axis, self.z_axis);
        let scale = self.determinant().recip();
        Mat3::from_cols(b.cross(c) * scale, c.cross(a) * scale, a.cross(b) * scale).transpose()
    }
}

impl Mul<Vec3> for Mat3 {
    type Output = Vec3;
    fn mul(self, v: Vec3) -> Vec3 {
        self.x_axis * v.x + self.y_axis * v.y + self.z_axis * v.z
    }
}

impl Mul for Mat3 {
    type Output = Mat3;
    fn mul(self, o: Mat3) -> Mat3 {
        Mat3::from_cols(self * o.x_axis, self * o.y_axis, self * o.z_axis)
    }
}

impl Mul<f32> for Mat3 {
    type Output = Mat3;
    fn mul(self, s: f32) -> Mat3 {
        Mat3::from_cols(self.x_axis * s, self.y_axis * s, self.z_axis * s)
    }
}

impl Add for Mat3 {
    type Output = Mat3;
    fn add(self, o: Mat3) -> Mat3 {
        Mat3::from_cols(self.x_axis + o.x_axis, self.y_axis + o.y_axis, self.z_axis + o.z_axis)
    }
}

impl Sub for Mat3 {
    type Output = Mat3;
    fn sub(self, o: Mat3) -> Mat3 {
        Mat3::from_cols(self.x_axis - o.x_axis, self.y_axis - o.y_axis, self.z_axis - o.z_axis)
    }
}
