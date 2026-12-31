use super::{Mat3, Mat4, Vec3, Vec4};
use std::ops::{Add, Mul, Neg, Sub};

/// The order of three turns, each about the axis it names, each in the frame the ones before
/// left. `YXZ` is heading, then pitch, then roll.
///
/// ```
/// use valkyrie_core::{EulerRot, Quat, Vec3};
///
/// let heading = Quat::from_euler(EulerRot::YXZ, 1.0, 0.0, 0.0);
/// assert!(heading.abs_diff_eq(Quat::from_rotation_y(1.0), 1e-6));
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum EulerRot {
    /// Heading, pitch, roll: the usual one, with y up.
    #[default]
    YXZ,
    /// x, y, z.
    XYZ,
    /// x, z, y.
    XZY,
    /// y, z, x.
    YZX,
    /// z, x, y.
    ZXY,
    /// z, y, x.
    ZYX,
}

impl EulerRot {
    /// The three axes in order, and 1 when they follow x, y, z around or -1.
    fn axes(self) -> ([usize; 3], f32) {
        match self {
            EulerRot::XYZ => ([0, 1, 2], 1.0),
            EulerRot::YZX => ([1, 2, 0], 1.0),
            EulerRot::ZXY => ([2, 0, 1], 1.0),
            EulerRot::XZY => ([0, 2, 1], -1.0),
            EulerRot::YXZ => ([1, 0, 2], -1.0),
            EulerRot::ZYX => ([2, 1, 0], -1.0),
        }
    }
}

/// A rotation as a unit quaternion, in the order components keep it: x, y, z, w.
///
/// ```
/// use valkyrie_core::{Quat, Vec3};
///
/// assert_eq!(Quat::IDENTITY * Vec3::X, Vec3::X);
/// ```
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Quat {
    /// Axis times the sine of half the angle: x.
    pub x: f32,
    /// The same: y.
    pub y: f32,
    /// The same: z.
    pub z: f32,
    /// The cosine of half the angle.
    pub w: f32,
}

impl Default for Quat {
    fn default() -> Self {
        Quat::IDENTITY
    }
}

impl Quat {
    /// No turn.
    ///
    /// ```
    /// assert_eq!(valkyrie_core::Quat::IDENTITY.w, 1.0);
    /// ```
    pub const IDENTITY: Quat = Quat::from_xyzw(0.0, 0.0, 0.0, 1.0);

    /// From its four parts, which should have length 1.
    ///
    /// ```
    /// use valkyrie_core::Quat;
    /// assert_eq!(Quat::from_xyzw(0.0, 0.0, 0.0, 1.0), Quat::IDENTITY);
    /// ```
    #[must_use]
    pub const fn from_xyzw(x: f32, y: f32, z: f32, w: f32) -> Self {
        Quat { x, y, z, w }
    }

    /// From the array components keep.
    ///
    /// ```
    /// use valkyrie_core::Quat;
    /// assert_eq!(Quat::from_array([0.0, 0.0, 0.0, 1.0]), Quat::IDENTITY);
    /// ```
    #[must_use]
    pub fn from_array(q: [f32; 4]) -> Self {
        Quat { x: q[0], y: q[1], z: q[2], w: q[3] }
    }

    /// As the array components keep.
    ///
    /// ```
    /// assert_eq!(valkyrie_core::Quat::IDENTITY.to_array(), [0.0, 0.0, 0.0, 1.0]);
    /// ```
    #[must_use]
    pub fn to_array(self) -> [f32; 4] {
        [self.x, self.y, self.z, self.w]
    }

    /// `angle` radians about `axis`, which must have length 1.
    ///
    /// ```
    /// use valkyrie_core::{Quat, Vec3};
    /// let quarter = Quat::from_axis_angle(Vec3::Y, std::f32::consts::FRAC_PI_2);
    /// assert!((quarter * Vec3::X + Vec3::Z).length() < 1e-6); // east turns north
    /// ```
    #[must_use]
    pub fn from_axis_angle(axis: Vec3, angle: f32) -> Self {
        let (sin, cos) = (angle * 0.5).sin_cos();
        Quat { x: axis.x * sin, y: axis.y * sin, z: axis.z * sin, w: cos }
    }

    /// About the direction of `v`, by its length in radians.
    ///
    /// ```
    /// use valkyrie_core::{Quat, Vec3};
    /// assert_eq!(Quat::from_scaled_axis(Vec3::ZERO), Quat::IDENTITY);
    /// ```
    #[must_use]
    pub fn from_scaled_axis(v: Vec3) -> Self {
        let angle = v.length();
        if angle == 0.0 { Quat::IDENTITY } else { Quat::from_axis_angle(v / angle, angle) }
    }

    /// `angle` radians about x.
    ///
    /// ```
    /// use valkyrie_core::{Quat, Vec3};
    /// assert!((Quat::from_rotation_x(1.0) * Vec3::X - Vec3::X).length() < 1e-6);
    /// ```
    #[must_use]
    pub fn from_rotation_x(angle: f32) -> Self {
        Quat::from_axis_angle(Vec3::X, angle)
    }

    /// `angle` radians about y, which is up: a turn of heading.
    ///
    /// ```
    /// use valkyrie_core::{Quat, Vec3};
    /// assert!((Quat::from_rotation_y(1.0) * Vec3::Y - Vec3::Y).length() < 1e-6);
    /// ```
    #[must_use]
    pub fn from_rotation_y(angle: f32) -> Self {
        Quat::from_axis_angle(Vec3::Y, angle)
    }

    /// `angle` radians about z.
    ///
    /// ```
    /// use valkyrie_core::{Quat, Vec3};
    /// assert!((Quat::from_rotation_z(1.0) * Vec3::Z - Vec3::Z).length() < 1e-6);
    /// ```
    #[must_use]
    pub fn from_rotation_z(angle: f32) -> Self {
        Quat::from_axis_angle(Vec3::Z, angle)
    }

    /// Three turns by `a`, `b` and `c` radians in the order given.
    ///
    /// ```
    /// use valkyrie_core::{EulerRot, Quat};
    /// assert_eq!(Quat::from_euler(EulerRot::XYZ, 0.0, 0.0, 0.0), Quat::IDENTITY);
    /// ```
    #[must_use]
    pub fn from_euler(order: EulerRot, a: f32, b: f32, c: f32) -> Self {
        let ([i, j, k], _) = order.axes();
        let axis = [Vec3::X, Vec3::Y, Vec3::Z];
        Quat::from_axis_angle(axis[i], a) * Quat::from_axis_angle(axis[j], b) * Quat::from_axis_angle(axis[k], c)
    }

    /// The three angles that [`Quat::from_euler`] makes this turn from. The middle one is
    /// within -pi/2 to pi/2; when it is at an end, the third is 0.
    ///
    /// ```
    /// use valkyrie_core::{EulerRot, Quat};
    /// let (heading, pitch, _) = Quat::from_rotation_y(1.0).to_euler(EulerRot::YXZ);
    /// assert!((heading - 1.0).abs() < 1e-5 && pitch.abs() < 1e-5);
    /// ```
    #[must_use]
    pub fn to_euler(self, order: EulerRot) -> (f32, f32, f32) {
        let ([i, j, k], sign) = order.axes();
        let m = Mat3::from_quat(self);
        let at = |row: usize, column: usize| m.col(column)[row];
        let sine = (sign * at(i, k)).clamp(-1.0, 1.0);
        let level = at(i, i).hypot(at(i, j));
        let b = sine.atan2(level);
        if level > 1e-6 {
            ((-sign * at(j, k)).atan2(at(k, k)), b, (-sign * at(i, j)).atan2(at(i, i)))
        } else {
            ((sign * at(k, j)).atan2(at(j, j)), b, 0.0)
        }
    }

    /// The turn of a matrix without size; see [`Quat::from_mat3`].
    ///
    /// ```
    /// use valkyrie_core::{Mat4, Quat};
    /// assert_eq!(Quat::from_mat4(Mat4::IDENTITY), Quat::IDENTITY);
    /// ```
    #[must_use]
    pub fn from_mat4(m: Mat4) -> Self {
        Quat::from_mat3(Mat3::from_mat4(m))
    }

    /// Whether no part differs by more than `most`. `q` and `-q` turn alike but are not equal.
    ///
    /// ```
    /// use valkyrie_core::Quat;
    /// assert!(Quat::IDENTITY.abs_diff_eq(Quat::IDENTITY, 0.0));
    /// ```
    #[must_use]
    pub fn abs_diff_eq(self, o: Self, most: f32) -> bool {
        Vec4::from(self.to_array()).abs_diff_eq(Vec4::from(o.to_array()), most)
    }

    /// The turn a matrix makes; its columns must be unit vectors at right angles.
    ///
    /// ```
    /// use valkyrie_core::{Mat3, Quat};
    /// assert_eq!(Quat::from_mat3(Mat3::IDENTITY), Quat::IDENTITY);
    /// ```
    #[must_use]
    pub fn from_mat3(m: Mat3) -> Self {
        let (a, b, c) = (m.x_axis, m.y_axis, m.z_axis);
        // Work from the largest of the four parts, so that nothing small is divided by.
        let (squared, parts) = if c.z <= 0.0 {
            let difference = b.y - a.x;
            let less = 1.0 - c.z;
            if difference <= 0.0 {
                let x = less - difference;
                (x, [x, a.y + b.x, a.z + c.x, b.z - c.y])
            } else {
                let y = less + difference;
                (y, [a.y + b.x, y, b.z + c.y, c.x - a.z])
            }
        } else {
            let sum = b.y + a.x;
            let more = 1.0 + c.z;
            if sum <= 0.0 {
                let z = more - sum;
                (z, [a.z + c.x, b.z + c.y, z, a.y - b.x])
            } else {
                let w = more + sum;
                (w, [b.z - c.y, c.x - a.z, a.y - b.x, w])
            }
        };
        let scale = 0.5 / squared.sqrt();
        Quat::from_array(parts.map(|p| p * scale))
    }

    /// The shortest turn that takes the unit vector `from` to the unit vector `to`.
    ///
    /// ```
    /// use valkyrie_core::{Quat, Vec3};
    /// let turn = Quat::from_rotation_arc(Vec3::X, Vec3::Y);
    /// assert!((turn * Vec3::X - Vec3::Y).length() < 1e-6);
    /// ```
    #[must_use]
    pub fn from_rotation_arc(from: Vec3, to: Vec3) -> Self {
        let dot = from.dot(to);
        if dot < -0.999_999 {
            // Half a turn about any axis at right angles to `from`.
            let axis = from.any_orthonormal_vector();
            return Quat { x: axis.x, y: axis.y, z: axis.z, w: 0.0 };
        }
        let c = from.cross(to);
        let w = 1.0 + dot;
        let length = (c.dot(c) + w * w).sqrt();
        Quat { x: c.x / length, y: c.y / length, z: c.z / length, w: w / length }
    }

    /// The axis, of length 1, and the angle in radians, 0 to two pi.
    ///
    /// ```
    /// use valkyrie_core::{Quat, Vec3};
    /// let (axis, angle) = Quat::from_rotation_y(1.0).to_axis_angle();
    /// assert!(axis.distance(Vec3::Y) < 1e-6 && (angle - 1.0).abs() < 1e-6);
    /// ```
    #[must_use]
    pub fn to_axis_angle(self) -> (Vec3, f32) {
        // The arc tangent keeps small angles exact, where the arc cosine of w does not.
        let v = Vec3::new(self.x, self.y, self.z);
        let sine = v.length();
        if sine >= 1e-8 { (v / sine, 2.0 * sine.atan2(self.w)) } else { (Vec3::X, 0.0) }
    }

    /// The axis times the angle, as [`Quat::from_scaled_axis`] takes it.
    ///
    /// ```
    /// use valkyrie_core::{Quat, Vec3};
    /// assert_eq!(Quat::IDENTITY.to_scaled_axis(), Vec3::ZERO);
    /// ```
    #[must_use]
    pub fn to_scaled_axis(self) -> Vec3 {
        let (axis, angle) = self.to_axis_angle();
        axis * angle
    }

    /// The turn back.
    ///
    /// ```
    /// use valkyrie_core::{Quat, Vec3};
    /// let turn = Quat::from_rotation_y(1.0);
    /// assert!((turn.conjugate() * (turn * Vec3::X) - Vec3::X).length() < 1e-6);
    /// ```
    #[must_use]
    pub fn conjugate(self) -> Self {
        Quat { x: -self.x, y: -self.y, z: -self.z, w: self.w }
    }

    /// The same as [`Quat::conjugate`] for a unit quaternion.
    ///
    /// ```
    /// use valkyrie_core::Quat;
    /// assert_eq!(Quat::IDENTITY.inverse(), Quat::IDENTITY.conjugate());
    /// ```
    #[must_use]
    pub fn inverse(self) -> Self {
        self.conjugate()
    }

    /// The dot product: the cosine of half the angle between two turns.
    ///
    /// ```
    /// use valkyrie_core::Quat;
    /// assert_eq!(Quat::IDENTITY.dot(Quat::IDENTITY), 1.0);
    /// ```
    #[must_use]
    pub fn dot(self, o: Self) -> f32 {
        Vec4::from(self.to_array()).dot(Vec4::from(o.to_array()))
    }

    /// The length squared; 1 for a rotation.
    ///
    /// ```
    /// assert_eq!(valkyrie_core::Quat::IDENTITY.length_squared(), 1.0);
    /// ```
    #[must_use]
    pub fn length_squared(self) -> f32 {
        self.dot(self)
    }

    /// The length.
    ///
    /// ```
    /// assert_eq!(valkyrie_core::Quat::IDENTITY.length(), 1.0);
    /// ```
    #[must_use]
    pub fn length(self) -> f32 {
        self.length_squared().sqrt()
    }

    /// Scaled to length 1. Many products drift from it.
    ///
    /// ```
    /// use valkyrie_core::Quat;
    /// assert_eq!(Quat::from_xyzw(0.0, 0.0, 0.0, 2.0).normalize(), Quat::IDENTITY);
    /// ```
    #[must_use]
    pub fn normalize(self) -> Self {
        self * self.length().recip()
    }

    /// Whether the length is 1, within 0.0001.
    ///
    /// ```
    /// assert!(valkyrie_core::Quat::IDENTITY.is_normalized());
    /// ```
    #[must_use]
    pub fn is_normalized(self) -> bool {
        (self.length_squared() - 1.0).abs() <= 2e-4
    }

    /// Whether every part is a finite number.
    ///
    /// ```
    /// assert!(valkyrie_core::Quat::IDENTITY.is_finite());
    /// ```
    #[must_use]
    pub fn is_finite(self) -> bool {
        self.to_array().iter().all(|x| x.is_finite())
    }

    /// The angle of the turn from one to the other, 0 to pi radians.
    ///
    /// ```
    /// use valkyrie_core::Quat;
    /// assert!((Quat::IDENTITY.angle_between(Quat::from_rotation_y(1.0)) - 1.0).abs() < 1e-5);
    /// ```
    #[must_use]
    pub fn angle_between(self, o: Self) -> f32 {
        2.0 * self.dot(o).abs().min(1.0).acos()
    }

    /// The short way towards `o`, straight through and scaled back to length 1: cheaper than
    /// [`Quat::slerp`], not at an even speed.
    ///
    /// ```
    /// use valkyrie_core::Quat;
    /// let o = Quat::from_rotation_y(1.0);
    /// assert!(Quat::IDENTITY.lerp(o, 1.0).angle_between(o) < 1e-3);
    /// ```
    #[must_use]
    pub fn lerp(self, o: Self, s: f32) -> Self {
        let near = if self.dot(o) >= 0.0 { o } else { -o };
        (self + (near - self) * s).normalize()
    }

    /// The short way towards `o` at an even speed, as `s` goes from 0 to 1.
    ///
    /// ```
    /// use valkyrie_core::Quat;
    /// let half = Quat::IDENTITY.slerp(Quat::from_rotation_y(1.0), 0.5);
    /// assert!(half.angle_between(Quat::from_rotation_y(0.5)) < 1e-3);
    /// ```
    #[must_use]
    pub fn slerp(self, o: Self, s: f32) -> Self {
        let (mut near, mut dot) = (o, self.dot(o));
        if dot < 0.0 {
            (near, dot) = (-o, -dot);
        }
        if dot > 1.0 - f32::EPSILON {
            return self.lerp(near, s);
        }
        let angle = dot.acos();
        (self * (angle * (1.0 - s)).sin() + near * (angle * s).sin()) * angle.sin().recip()
    }

    /// Towards `o` by at most `angle` radians.
    ///
    /// ```
    /// use valkyrie_core::Quat;
    /// let o = Quat::from_rotation_y(1.0);
    /// assert_eq!(Quat::IDENTITY.rotate_towards(Quat::IDENTITY, 0.1), Quat::IDENTITY);
    /// assert!(Quat::IDENTITY.rotate_towards(o, 0.25).angle_between(o) < 0.76);
    /// ```
    #[must_use]
    pub fn rotate_towards(self, o: Self, angle: f32) -> Self {
        let apart = self.angle_between(o);
        if apart <= 1e-4 { o } else { self.slerp(o, (angle / apart).clamp(-1.0, 1.0)) }
    }
}

impl Mul<Vec3> for Quat {
    type Output = Vec3;
    fn mul(self, v: Vec3) -> Vec3 {
        let q = Vec3::new(self.x, self.y, self.z);
        let t = 2.0 * q.cross(v);
        v + t * self.w + q.cross(t)
    }
}

impl Mul for Quat {
    type Output = Quat;
    /// First `o`, then `self`.
    fn mul(self, o: Quat) -> Quat {
        Quat {
            x: self.w * o.x + self.x * o.w + self.y * o.z - self.z * o.y,
            y: self.w * o.y - self.x * o.z + self.y * o.w + self.z * o.x,
            z: self.w * o.z + self.x * o.y - self.y * o.x + self.z * o.w,
            w: self.w * o.w - self.x * o.x - self.y * o.y - self.z * o.z,
        }
    }
}

impl Mul<f32> for Quat {
    type Output = Quat;
    fn mul(self, s: f32) -> Quat {
        Quat::from_array(self.to_array().map(|x| x * s))
    }
}

impl Add for Quat {
    type Output = Quat;
    fn add(self, o: Quat) -> Quat {
        Quat { x: self.x + o.x, y: self.y + o.y, z: self.z + o.z, w: self.w + o.w }
    }
}

impl Sub for Quat {
    type Output = Quat;
    fn sub(self, o: Quat) -> Quat {
        Quat { x: self.x - o.x, y: self.y - o.y, z: self.z - o.z, w: self.w - o.w }
    }
}

impl Neg for Quat {
    type Output = Quat;
    /// The same turn.
    fn neg(self) -> Quat {
        self * -1.0
    }
}
