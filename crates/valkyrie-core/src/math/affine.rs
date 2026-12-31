use super::{Mat3, Mat4, Quat, Vec3};
use std::ops::Mul;

/// A turn and size followed by a move: a transform without the fourth row. `glam` calls it
/// `Affine3A`; PhysX's `PxTransform` is one without size.
///
/// ```
/// use valkyrie_core::{Affine3, Quat, Vec3};
///
/// let pose = Affine3::from_rotation_translation(Quat::IDENTITY, Vec3::Y);
/// assert_eq!(pose.inverse().transform_point3(Vec3::Y), Vec3::ZERO);
/// ```
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Affine3 {
    /// Turn and size.
    pub matrix3: Mat3,
    /// The move, applied after.
    pub translation: Vec3,
}

impl Default for Affine3 {
    fn default() -> Self {
        Affine3::IDENTITY
    }
}

impl Affine3 {
    /// Changes nothing.
    ///
    /// ```
    /// use valkyrie_core::{Affine3, Vec3};
    /// assert_eq!(Affine3::IDENTITY.transform_point3(Vec3::ONE), Vec3::ONE);
    /// ```
    pub const IDENTITY: Affine3 = Affine3 { matrix3: Mat3::IDENTITY, translation: Vec3::ZERO };

    /// Moves by `t`.
    ///
    /// ```
    /// use valkyrie_core::{Affine3, Vec3};
    /// assert_eq!(Affine3::from_translation(Vec3::ONE).translation, Vec3::ONE);
    /// ```
    #[must_use]
    pub fn from_translation(t: Vec3) -> Self {
        Affine3 { matrix3: Mat3::IDENTITY, translation: t }
    }

    /// Turns, then moves.
    ///
    /// ```
    /// use valkyrie_core::{Affine3, Quat, Vec3};
    /// let pose = Affine3::from_rotation_translation(Quat::IDENTITY, Vec3::ZERO);
    /// assert_eq!(pose, Affine3::IDENTITY);
    /// ```
    #[must_use]
    pub fn from_rotation_translation(q: Quat, t: Vec3) -> Self {
        Affine3 { matrix3: Mat3::from_quat(q), translation: t }
    }

    /// Scales, then turns, then moves.
    ///
    /// ```
    /// use valkyrie_core::{Affine3, Quat, Vec3};
    /// let a = Affine3::from_scale_rotation_translation(Vec3::splat(2.0), Quat::IDENTITY, Vec3::ZERO);
    /// assert_eq!(a.transform_point3(Vec3::X), Vec3::X * 2.0);
    /// ```
    #[must_use]
    pub fn from_scale_rotation_translation(s: Vec3, q: Quat, t: Vec3) -> Self {
        let turn = Mat3::from_quat(q);
        let matrix3 = Mat3::from_cols(turn.x_axis * s.x, turn.y_axis * s.y, turn.z_axis * s.z);
        Affine3 { matrix3, translation: t }
    }

    /// Size, turn and move; see [`Mat4::to_scale_rotation_translation`].
    ///
    /// ```
    /// use valkyrie_core::{Affine3, Vec3};
    /// assert_eq!(Affine3::IDENTITY.to_scale_rotation_translation().0, Vec3::ONE);
    /// ```
    #[must_use]
    pub fn to_scale_rotation_translation(self) -> (Vec3, Quat, Vec3) {
        Mat4::from(self).to_scale_rotation_translation()
    }

    /// Where a point goes.
    ///
    /// ```
    /// use valkyrie_core::{Affine3, Vec3};
    /// assert_eq!(Affine3::IDENTITY.transform_point3(Vec3::X), Vec3::X);
    /// ```
    #[must_use]
    pub fn transform_point3(self, p: Vec3) -> Vec3 {
        self.matrix3 * p + self.translation
    }

    /// Where a direction goes: moving does not change it.
    ///
    /// ```
    /// use valkyrie_core::{Affine3, Vec3};
    /// assert_eq!(Affine3::from_translation(Vec3::ONE).transform_vector3(Vec3::X), Vec3::X);
    /// ```
    #[must_use]
    pub fn transform_vector3(self, v: Vec3) -> Vec3 {
        self.matrix3 * v
    }

    /// Undoes it. Not finite when a size is 0.
    ///
    /// ```
    /// use valkyrie_core::Affine3;
    /// assert_eq!(Affine3::IDENTITY.inverse(), Affine3::IDENTITY);
    /// ```
    #[must_use]
    pub fn inverse(self) -> Self {
        let matrix3 = self.matrix3.inverse();
        Affine3 { matrix3, translation: -(matrix3 * self.translation) }
    }
}

impl Mul for Affine3 {
    type Output = Affine3;
    /// First `o`, then `self`.
    fn mul(self, o: Affine3) -> Affine3 {
        Affine3 { matrix3: self.matrix3 * o.matrix3, translation: self.transform_point3(o.translation) }
    }
}

impl From<Affine3> for Mat4 {
    fn from(a: Affine3) -> Mat4 {
        let m = a.matrix3;
        Mat4::from_cols(m.x_axis.extend(0.0), m.y_axis.extend(0.0), m.z_axis.extend(0.0), a.translation.extend(1.0))
    }
}
