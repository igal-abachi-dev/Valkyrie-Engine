//! Two, three and four numbers. What they share is written once, in `common!`.

use super::Quat;
use std::iter::Sum;
use std::ops::{Add, AddAssign, Div, DivAssign, Index, IndexMut, Mul, MulAssign, Neg, Sub, SubAssign};

/// One documented method: its purpose and an example that uses the type as `V`.
macro_rules! doc {
    ($type:ident, $purpose:literal, $example:literal) => {
        concat!($purpose, "\n\n```\nuse valkyrie_core::", stringify!($type), " as V;\n", $example, "\n```")
    };
}

macro_rules! common {
    ($t:ident, $n:literal, $($f:ident),+) => {
        impl $t {
            #[doc = doc!($t, "All zero.", "assert_eq!(V::ZERO.length(), 0.0);")]
            pub const ZERO: $t = $t::splat(0.0);
            #[doc = doc!($t, "All one.", "assert_eq!(V::ONE.min_element(), 1.0);")]
            pub const ONE: $t = $t::splat(1.0);

            #[doc = doc!($t, "Every part `v`.", "assert_eq!(V::splat(2.0).max_element(), 2.0);")]
            #[must_use]
            pub const fn splat(v: f32) -> Self {
                $t { $($f: v),+ }
            }

            #[doc = doc!($t, "From the array components keep.", "assert_eq!(V::from_array(V::ONE.to_array()), V::ONE);")]
            #[must_use]
            pub fn from_array(a: [f32; $n]) -> Self {
                let [$($f),+] = a;
                $t { $($f),+ }
            }

            #[doc = doc!($t, "As an array.", "assert_eq!(V::ZERO.to_array()[0], 0.0);")]
            #[must_use]
            pub fn to_array(self) -> [f32; $n] {
                [$(self.$f),+]
            }

            #[doc = doc!($t, "Each part through `f`.", "assert_eq!(V::ONE.map(|x| x * 3.0), V::splat(3.0));")]
            #[must_use]
            pub fn map(self, f: impl Fn(f32) -> f32) -> Self {
                $t { $($f: f(self.$f)),+ }
            }

            #[doc = doc!($t, "Each pair of parts through `f`.", "assert_eq!(V::ONE.zip(V::ONE, |a, b| a + b), V::splat(2.0));")]
            #[must_use]
            pub fn zip(self, o: Self, f: impl Fn(f32, f32) -> f32) -> Self {
                $t { $($f: f(self.$f, o.$f)),+ }
            }

            #[doc = doc!($t, "The dot product.", "assert_eq!(V::ONE.dot(V::ZERO), 0.0);")]
            #[must_use]
            pub fn dot(self, o: Self) -> f32 {
                let products = [$(self.$f * o.$f),+];
                products[1..].iter().fold(products[0], |sum, &x| sum + x)
            }

            #[doc = doc!($t, "The length squared.", "assert_eq!(V::ZERO.length_squared(), 0.0);")]
            #[must_use]
            pub fn length_squared(self) -> f32 {
                self.dot(self)
            }

            #[doc = doc!($t, "The length.", "assert_eq!(V::splat(0.0).length(), 0.0);")]
            #[must_use]
            pub fn length(self) -> f32 {
                self.length_squared().sqrt()
            }

            #[doc = doc!($t, "One over the length; infinite for zero.", "assert!(V::ZERO.length_recip().is_infinite());")]
            #[must_use]
            pub fn length_recip(self) -> f32 {
                self.length().recip()
            }

            #[doc = doc!($t, "How far apart two points are.", "assert_eq!(V::ONE.distance(V::ONE), 0.0);")]
            #[must_use]
            pub fn distance(self, o: Self) -> f32 {
                (self - o).length()
            }

            #[doc = doc!($t, "The distance squared.", "assert_eq!(V::ONE.distance_squared(V::ONE), 0.0);")]
            #[must_use]
            pub fn distance_squared(self, o: Self) -> f32 {
                (self - o).length_squared()
            }

            #[doc = doc!($t, "Scaled to length 1. Not a number for zero: see `normalize_or`.", "assert!((V::ONE.normalize().length() - 1.0).abs() < 1e-6);")]
            #[must_use]
            pub fn normalize(self) -> Self {
                self * self.length_recip()
            }

            #[doc = doc!($t, "Scaled to length 1, or `None` when it has no length or is not finite.", "assert_eq!(V::ZERO.try_normalize(), None);")]
            #[must_use]
            pub fn try_normalize(self) -> Option<Self> {
                let scale = self.length_recip();
                (scale.is_finite() && scale > 0.0).then(|| self * scale)
            }

            #[doc = doc!($t, "Scaled to length 1, or `otherwise`.", "assert_eq!(V::ZERO.normalize_or(V::ONE), V::ONE);")]
            #[must_use]
            pub fn normalize_or(self, otherwise: Self) -> Self {
                self.try_normalize().unwrap_or(otherwise)
            }

            #[doc = doc!($t, "Scaled to length 1, or zero.", "assert_eq!(V::ZERO.normalize_or_zero(), V::ZERO);")]
            #[must_use]
            pub fn normalize_or_zero(self) -> Self {
                self.normalize_or(Self::ZERO)
            }

            #[doc = doc!($t, "Whether the length is 1, within 0.0001.", "assert!(!V::ZERO.is_normalized());")]
            #[must_use]
            pub fn is_normalized(self) -> bool {
                (self.length_squared() - 1.0).abs() <= 2e-4
            }

            #[doc = doc!($t, "Whether every part is a finite number.", "assert!(V::ONE.is_finite());")]
            #[must_use]
            pub fn is_finite(self) -> bool {
                $(self.$f.is_finite())&&+
            }

            #[doc = doc!($t, "Whether any part is not a number.", "assert!(V::splat(f32::NAN).is_nan());")]
            #[must_use]
            pub fn is_nan(self) -> bool {
                $(self.$f.is_nan())||+
            }

            #[doc = doc!($t, "Each part without its sign.", "assert_eq!((-V::ONE).abs(), V::ONE);")]
            #[must_use]
            pub fn abs(self) -> Self {
                self.map(f32::abs)
            }

            #[doc = doc!($t, "1 or -1, by each part's sign.", "assert_eq!(V::splat(-5.0).signum(), -V::ONE);")]
            #[must_use]
            pub fn signum(self) -> Self {
                self.map(f32::signum)
            }

            #[doc = doc!($t, "One over each part.", "assert_eq!(V::splat(2.0).recip(), V::splat(0.5));")]
            #[must_use]
            pub fn recip(self) -> Self {
                self.map(f32::recip)
            }

            #[doc = doc!($t, "Each part without its fraction.", "assert_eq!(V::splat(-1.5).trunc(), -V::ONE);")]
            #[must_use]
            pub fn trunc(self) -> Self {
                self.map(f32::trunc)
            }

            #[doc = doc!($t, "The remainder of each part, never negative.", "assert_eq!(V::splat(-1.0).rem_euclid(V::splat(4.0)), V::splat(3.0));")]
            #[must_use]
            pub fn rem_euclid(self, o: Self) -> Self {
                self.zip(o, f32::rem_euclid)
            }

            #[doc = doc!($t, "Whether no part differs by more than `most`.", "assert!(V::ONE.abs_diff_eq(V::splat(1.001), 0.01));")]
            #[must_use]
            pub fn abs_diff_eq(self, o: Self, most: f32) -> bool {
                (self - o).abs().max_element() <= most
            }

            #[doc = doc!($t, "Each part rounded down.", "assert_eq!(V::splat(1.5).floor(), V::ONE);")]
            #[must_use]
            pub fn floor(self) -> Self {
                self.map(f32::floor)
            }

            #[doc = doc!($t, "Each part rounded up.", "assert_eq!(V::splat(0.5).ceil(), V::ONE);")]
            #[must_use]
            pub fn ceil(self) -> Self {
                self.map(f32::ceil)
            }

            #[doc = doc!($t, "Each part rounded to the nearest, halves away from zero.", "assert_eq!(V::splat(0.5).round(), V::ONE);")]
            #[must_use]
            pub fn round(self) -> Self {
                self.map(f32::round)
            }

            #[doc = doc!($t, "The smaller of each pair.", "assert_eq!(V::ONE.min(V::ZERO), V::ZERO);")]
            #[must_use]
            pub fn min(self, o: Self) -> Self {
                self.zip(o, f32::min)
            }

            #[doc = doc!($t, "The larger of each pair.", "assert_eq!(V::ONE.max(V::ZERO), V::ONE);")]
            #[must_use]
            pub fn max(self, o: Self) -> Self {
                self.zip(o, f32::max)
            }

            #[doc = doc!($t, "Each part held between those of `low` and `high`.", "assert_eq!(V::splat(9.0).clamp(V::ZERO, V::ONE), V::ONE);")]
            #[must_use]
            pub fn clamp(self, low: Self, high: Self) -> Self {
                self.max(low).min(high)
            }

            #[doc = doc!($t, "The smallest part.", "assert_eq!(V::ONE.min_element(), 1.0);")]
            #[must_use]
            pub fn min_element(self) -> f32 {
                self.to_array().into_iter().fold(f32::INFINITY, f32::min)
            }

            #[doc = doc!($t, "The largest part.", "assert_eq!(V::ONE.max_element(), 1.0);")]
            #[must_use]
            pub fn max_element(self) -> f32 {
                self.to_array().into_iter().fold(f32::NEG_INFINITY, f32::max)
            }

            #[doc = doc!($t, "The parts added.", "assert_eq!(V::ZERO.element_sum(), 0.0);")]
            #[must_use]
            pub fn element_sum(self) -> f32 {
                self.dot(Self::ONE)
            }

            #[doc = doc!($t, "The parts multiplied.", "assert_eq!(V::ONE.element_product(), 1.0);")]
            #[must_use]
            pub fn element_product(self) -> f32 {
                self.to_array().into_iter().product()
            }

            #[doc = doc!($t, "From here to `o` as `s` goes from 0 to 1, and beyond.", "assert_eq!(V::ZERO.lerp(V::ONE, 0.5), V::splat(0.5));")]
            #[must_use]
            pub fn lerp(self, o: Self, s: f32) -> Self {
                self * (1.0 - s) + o * s
            }

            #[doc = doc!($t, "Half way between two points.", "assert_eq!(V::ZERO.midpoint(V::ONE), V::splat(0.5));")]
            #[must_use]
            pub fn midpoint(self, o: Self) -> Self {
                (self + o) * 0.5
            }

            #[doc = doc!($t, "Towards `o` by at most `step`, without passing it.", "assert_eq!(V::ZERO.move_towards(V::ONE, 100.0), V::ONE);")]
            #[must_use]
            pub fn move_towards(self, o: Self, step: f32) -> Self {
                let to = o - self;
                let length = to.length();
                if length <= step || length <= 1e-4 { o } else { self + to / length * step }
            }

            #[doc = doc!($t, "No longer than `most`.", "assert!(V::splat(9.0).clamp_length_max(1.0).length() < 1.001);")]
            #[must_use]
            pub fn clamp_length_max(self, most: f32) -> Self {
                self.clamp_length(0.0, most)
            }

            #[doc = doc!($t, "No shorter than `least`; zero stays zero.", "assert!(V::splat(0.1).clamp_length_min(5.0).length() > 4.999);")]
            #[must_use]
            pub fn clamp_length_min(self, least: f32) -> Self {
                self.clamp_length(least, f32::INFINITY)
            }

            #[doc = doc!($t, "With a length between `least` and `most`.", "assert_eq!(V::ZERO.clamp_length(1.0, 2.0), V::ZERO);")]
            #[must_use]
            pub fn clamp_length(self, least: f32, most: f32) -> Self {
                let squared = self.length_squared();
                if squared > most * most {
                    self / squared.sqrt() * most
                } else if squared < least * least && squared > 0.0 {
                    self / squared.sqrt() * least
                } else {
                    self
                }
            }

            #[doc = doc!($t, "The part along `o`, which must not be zero.", "assert_eq!(V::ONE.project_onto(V::ONE), V::ONE);")]
            #[must_use]
            pub fn project_onto(self, o: Self) -> Self {
                o * (self.dot(o) / o.length_squared())
            }

            #[doc = doc!($t, "The part along `o`, which must have length 1.", "assert_eq!(V::ZERO.project_onto_normalized(V::ONE), V::ZERO);")]
            #[must_use]
            pub fn project_onto_normalized(self, o: Self) -> Self {
                o * self.dot(o)
            }

            #[doc = doc!($t, "The part at right angles to `o`, which must not be zero.", "assert_eq!(V::ONE.reject_from(V::ONE), V::ZERO);")]
            #[must_use]
            pub fn reject_from(self, o: Self) -> Self {
                self - self.project_onto(o)
            }
        }

        impl From<[f32; $n]> for $t {
            fn from(a: [f32; $n]) -> Self {
                $t::from_array(a)
            }
        }
        impl From<$t> for [f32; $n] {
            fn from(v: $t) -> Self {
                v.to_array()
            }
        }
        impl Index<usize> for $t {
            type Output = f32;
            fn index(&self, i: usize) -> &f32 {
                [$(&self.$f),+][i]
            }
        }
        impl IndexMut<usize> for $t {
            fn index_mut(&mut self, i: usize) -> &mut f32 {
                [$(&mut self.$f),+].into_iter().nth(i).expect("a vector has no part there")
            }
        }
        impl Add for $t {
            type Output = $t;
            fn add(self, o: $t) -> $t {
                $t { $($f: self.$f + o.$f),+ }
            }
        }
        impl Sub for $t {
            type Output = $t;
            fn sub(self, o: $t) -> $t {
                $t { $($f: self.$f - o.$f),+ }
            }
        }
        impl Mul for $t {
            type Output = $t;
            fn mul(self, o: $t) -> $t {
                $t { $($f: self.$f * o.$f),+ }
            }
        }
        impl Div for $t {
            type Output = $t;
            fn div(self, o: $t) -> $t {
                $t { $($f: self.$f / o.$f),+ }
            }
        }
        impl Neg for $t {
            type Output = $t;
            fn neg(self) -> $t {
                $t { $($f: -self.$f),+ }
            }
        }
        impl Mul<f32> for $t {
            type Output = $t;
            fn mul(self, s: f32) -> $t {
                $t { $($f: self.$f * s),+ }
            }
        }
        impl Mul<$t> for f32 {
            type Output = $t;
            fn mul(self, v: $t) -> $t {
                v * self
            }
        }
        impl Div<f32> for $t {
            type Output = $t;
            fn div(self, s: f32) -> $t {
                $t { $($f: self.$f / s),+ }
            }
        }
        impl AddAssign for $t {
            fn add_assign(&mut self, o: $t) {
                *self = *self + o;
            }
        }
        impl SubAssign for $t {
            fn sub_assign(&mut self, o: $t) {
                *self = *self - o;
            }
        }
        impl MulAssign for $t {
            fn mul_assign(&mut self, o: $t) {
                *self = *self * o;
            }
        }
        impl DivAssign for $t {
            fn div_assign(&mut self, o: $t) {
                *self = *self / o;
            }
        }
        impl Add<f32> for $t {
            type Output = $t;
            fn add(self, s: f32) -> $t {
                $t { $($f: self.$f + s),+ }
            }
        }
        impl Sub<f32> for $t {
            type Output = $t;
            fn sub(self, s: f32) -> $t {
                $t { $($f: self.$f - s),+ }
            }
        }
        impl MulAssign<f32> for $t {
            fn mul_assign(&mut self, s: f32) {
                *self = *self * s;
            }
        }
        impl DivAssign<f32> for $t {
            fn div_assign(&mut self, s: f32) {
                *self = *self / s;
            }
        }
        impl Sum for $t {
            fn sum<I: Iterator<Item = $t>>(values: I) -> $t {
                values.fold($t::ZERO, Add::add)
            }
        }
    };
}

/// Two numbers: a point on a picture or a map, a stick of a controller.
///
/// ```
/// use valkyrie_core::Vec2;
///
/// assert_eq!(Vec2::new(3.0, 4.0).length(), 5.0);
/// ```
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct Vec2 {
    /// Across.
    pub x: f32,
    /// Down or up, as the user of it says.
    pub y: f32,
}

/// Three numbers: a direction, a point near an origin, a speed. The units are the caller's.
///
/// ```
/// use valkyrie_core::Vec3;
///
/// let up = Vec3::Y * 2.0;
/// assert_eq!((Vec3::X + up).to_array(), [1.0, 2.0, 0.0]);
/// ```
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct Vec3 {
    /// East.
    pub x: f32,
    /// Up.
    pub y: f32,
    /// South.
    pub z: f32,
}

/// Four numbers: a point for a 4 by 4 matrix, a colour with alpha.
///
/// ```
/// use valkyrie_core::Vec4;
///
/// assert_eq!(Vec4::new(1.0, 2.0, 3.0, 1.0).truncate().y, 2.0);
/// ```
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct Vec4 {
    /// The first.
    pub x: f32,
    /// The second.
    pub y: f32,
    /// The third.
    pub z: f32,
    /// The fourth.
    pub w: f32,
}

common!(Vec2, 2, x, y);
common!(Vec3, 3, x, y, z);
common!(Vec4, 4, x, y, z, w);

impl Vec2 {
    #[doc = doc!(Vec2, "(1, 0).", "assert_eq!(V::X.x, 1.0);")]
    pub const X: Vec2 = Vec2::new(1.0, 0.0);
    #[doc = doc!(Vec2, "(0, 1).", "assert_eq!(V::Y.y, 1.0);")]
    pub const Y: Vec2 = Vec2::new(0.0, 1.0);

    #[doc = doc!(Vec2, "From its two parts.", "assert_eq!(V::new(1.0, 2.0).y, 2.0);")]
    #[must_use]
    pub const fn new(x: f32, y: f32) -> Self {
        Vec2 { x, y }
    }

    #[doc = doc!(Vec2, "With a third part.", "assert_eq!(V::ONE.extend(0.0).z, 0.0);")]
    #[must_use]
    pub const fn extend(self, z: f32) -> Vec3 {
        Vec3::new(self.x, self.y, z)
    }

    #[doc = doc!(Vec2, "Turned a quarter counter-clockwise.", "assert_eq!(V::X.perp(), V::Y);")]
    #[must_use]
    pub fn perp(self) -> Self {
        Vec2::new(-self.y, self.x)
    }

    #[doc = doc!(Vec2, "The z of the cross product: positive when `o` is counter-clockwise from this.", "assert_eq!(V::X.perp_dot(V::Y), 1.0);")]
    #[must_use]
    pub fn perp_dot(self, o: Self) -> f32 {
        self.x * o.y - self.y * o.x
    }

    #[doc = doc!(Vec2, "The unit vector at `angle` radians from x.", "assert!(V::from_angle(0.0).distance(V::X) < 1e-6);")]
    #[must_use]
    pub fn from_angle(angle: f32) -> Self {
        let (sin, cos) = angle.sin_cos();
        Vec2::new(cos, sin)
    }

    #[doc = doc!(Vec2, "The angle from x, in radians, -pi to pi.", "assert_eq!(V::X.to_angle(), 0.0);")]
    #[must_use]
    pub fn to_angle(self) -> f32 {
        self.y.atan2(self.x)
    }

    #[doc = doc!(Vec2, "`o` turned by this unit vector's angle.", "assert_eq!(V::X.rotate(V::Y), V::Y);")]
    #[must_use]
    pub fn rotate(self, o: Self) -> Self {
        Vec2::new(self.x * o.x - self.y * o.y, self.y * o.x + self.x * o.y)
    }
}

impl Vec3 {
    #[doc = doc!(Vec3, "(1, 0, 0).", "assert_eq!(V::X.x, 1.0);")]
    pub const X: Vec3 = Vec3::new(1.0, 0.0, 0.0);
    #[doc = doc!(Vec3, "(0, 1, 0).", "assert_eq!(V::Y.y, 1.0);")]
    pub const Y: Vec3 = Vec3::new(0.0, 1.0, 0.0);
    #[doc = doc!(Vec3, "(0, 0, 1).", "assert_eq!(V::Z.z, 1.0);")]
    pub const Z: Vec3 = Vec3::new(0.0, 0.0, 1.0);
    #[doc = doc!(Vec3, "(-1, 0, 0).", "assert_eq!(V::NEG_X, -V::X);")]
    pub const NEG_X: Vec3 = Vec3::new(-1.0, 0.0, 0.0);
    #[doc = doc!(Vec3, "(0, -1, 0): down.", "assert_eq!(V::NEG_Y, -V::Y);")]
    pub const NEG_Y: Vec3 = Vec3::new(0.0, -1.0, 0.0);
    #[doc = doc!(Vec3, "(0, 0, -1).", "assert_eq!(V::NEG_Z, -V::Z);")]
    pub const NEG_Z: Vec3 = Vec3::new(0.0, 0.0, -1.0);

    #[doc = doc!(Vec3, "From its three parts.", "assert_eq!(V::new(1.0, 2.0, 3.0).z, 3.0);")]
    #[must_use]
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Vec3 { x, y, z }
    }

    #[doc = doc!(Vec3, "With a fourth part.", "assert_eq!(V::ONE.extend(0.0).w, 0.0);")]
    #[must_use]
    pub const fn extend(self, w: f32) -> Vec4 {
        Vec4::new(self.x, self.y, self.z, w)
    }

    #[doc = doc!(Vec3, "x and y.", "assert_eq!(V::ONE.xy().y, 1.0);")]
    #[must_use]
    pub const fn xy(self) -> Vec2 {
        Vec2::new(self.x, self.y)
    }

    #[doc = doc!(Vec3, "x and z: the ground plane.", "assert_eq!(V::Z.xz().y, 1.0);")]
    #[must_use]
    pub const fn xz(self) -> Vec2 {
        Vec2::new(self.x, self.z)
    }

    #[doc = doc!(Vec3, "With another x.", "assert_eq!(V::ZERO.with_x(1.0), V::X);")]
    #[must_use]
    pub const fn with_x(self, x: f32) -> Self {
        Vec3::new(x, self.y, self.z)
    }

    #[doc = doc!(Vec3, "With another y.", "assert_eq!(V::ZERO.with_y(1.0), V::Y);")]
    #[must_use]
    pub const fn with_y(self, y: f32) -> Self {
        Vec3::new(self.x, y, self.z)
    }

    #[doc = doc!(Vec3, "With another z.", "assert_eq!(V::ZERO.with_z(1.0), V::Z);")]
    #[must_use]
    pub const fn with_z(self, z: f32) -> Self {
        Vec3::new(self.x, self.y, z)
    }

    #[doc = doc!(Vec3, "Turned `angle` radians about x.", "assert!(V::Y.rotate_x(std::f32::consts::FRAC_PI_2).abs_diff_eq(V::Z, 1e-6));")]
    #[must_use]
    pub fn rotate_x(self, angle: f32) -> Self {
        let (sin, cos) = angle.sin_cos();
        Vec3::new(self.x, self.y * cos - self.z * sin, self.y * sin + self.z * cos)
    }

    #[doc = doc!(Vec3, "Turned `angle` radians about y, which is up.", "assert!(V::Z.rotate_y(std::f32::consts::FRAC_PI_2).abs_diff_eq(V::X, 1e-6));")]
    #[must_use]
    pub fn rotate_y(self, angle: f32) -> Self {
        let (sin, cos) = angle.sin_cos();
        Vec3::new(self.x * cos + self.z * sin, self.y, self.z * cos - self.x * sin)
    }

    #[doc = doc!(Vec3, "Turned `angle` radians about z.", "assert!(V::X.rotate_z(std::f32::consts::FRAC_PI_2).abs_diff_eq(V::Y, 1e-6));")]
    #[must_use]
    pub fn rotate_z(self, angle: f32) -> Self {
        let (sin, cos) = angle.sin_cos();
        Vec3::new(self.x * cos - self.y * sin, self.x * sin + self.y * cos, self.z)
    }

    #[doc = doc!(Vec3, "Turned `angle` radians about `axis`, of length 1.", "assert!(V::X.rotate_axis(V::X, 1.0).abs_diff_eq(V::X, 1e-6));")]
    #[must_use]
    pub fn rotate_axis(self, axis: Self, angle: f32) -> Self {
        Quat::from_axis_angle(axis, angle) * self
    }

    #[doc = doc!(Vec3, "Turned towards `o` by at most `angle` radians, keeping its length.", "assert!(V::X.rotate_towards(V::Y, 9.0).abs_diff_eq(V::Y, 1e-6));")]
    #[must_use]
    pub fn rotate_towards(self, o: Self, angle: f32) -> Self {
        let apart = self.angle_between(o);
        // A negative angle turns away, at most to the opposite side.
        let turn = angle.clamp(apart - std::f32::consts::PI, apart);
        let axis = self.cross(o).try_normalize().unwrap_or_else(|| self.any_orthogonal_vector().normalize());
        Quat::from_axis_angle(axis, turn) * self
    }

    #[doc = doc!(Vec3, "From this direction to `o` at an even speed, the length changing evenly too.", "assert!(V::X.slerp(V::Y, 0.5).abs_diff_eq((V::X + V::Y).normalize(), 1e-6));")]
    #[must_use]
    pub fn slerp(self, o: Self, s: f32) -> Self {
        let (from, to) = (self.length(), o.length());
        let cosine = self.dot(o) / (from * to);
        if cosine.abs() >= 1.0 - 3e-7 {
            if cosine > 0.0 {
                return self.lerp(o, s);
            }
            let axis = self.any_orthogonal_vector().normalize();
            let turned = Quat::from_axis_angle(axis, std::f32::consts::PI * s) * self;
            return turned * ((from + (to - from) * s) / from);
        }
        let apart = cosine.clamp(-1.0, 1.0).acos();
        let turned = self / from * (apart * (1.0 - s)).sin() + o / to * (apart * s).sin();
        turned * ((from + (to - from) * s) / apart.sin())
    }

    #[doc = doc!(Vec3, "Without z.", "assert_eq!(V::Z.truncate().x, 0.0);")]
    #[must_use]
    pub const fn truncate(self) -> Vec2 {
        Vec2::new(self.x, self.y)
    }

    #[doc = doc!(Vec3, "The vector at right angles to both, by the right-hand rule.", "assert_eq!(V::X.cross(V::Y), V::Z);")]
    #[must_use]
    pub fn cross(self, o: Self) -> Self {
        Vec3::new(self.y * o.z - self.z * o.y, self.z * o.x - self.x * o.z, self.x * o.y - self.y * o.x)
    }

    #[doc = doc!(Vec3, "The angle between two vectors, 0 to pi radians.", "assert!((V::X.angle_between(V::Y) - std::f32::consts::FRAC_PI_2).abs() < 1e-6);")]
    #[must_use]
    pub fn angle_between(self, o: Self) -> f32 {
        (self.dot(o) / (self.length_squared() * o.length_squared()).sqrt()).clamp(-1.0, 1.0).acos()
    }

    #[doc = doc!(Vec3, "Mirrored in the plane whose normal is `normal`, of length 1.", "assert_eq!(V::NEG_Y.reflect(V::Y), V::Y);")]
    #[must_use]
    pub fn reflect(self, normal: Self) -> Self {
        self - normal * (2.0 * self.dot(normal))
    }

    #[doc = doc!(Vec3, "Some vector at right angles to this one.", "assert_eq!(V::Y.any_orthogonal_vector().dot(V::Y), 0.0);")]
    #[must_use]
    pub fn any_orthogonal_vector(self) -> Self {
        if self.x.abs() > self.y.abs() { Vec3::new(-self.z, 0.0, self.x) } else { Vec3::new(0.0, self.z, -self.y) }
    }

    #[doc = doc!(Vec3, "A unit vector at right angles to this one, which must have length 1.", "assert_eq!(V::Y.any_orthonormal_vector().dot(V::Y), 0.0);")]
    #[must_use]
    pub fn any_orthonormal_vector(self) -> Self {
        self.any_orthonormal_pair().1
    }

    #[doc = doc!(Vec3, "Two unit vectors at right angles to this one, which must have length 1, and to each other.", "let (a, b) = V::Z.any_orthonormal_pair();\nassert_eq!(a.dot(b), 0.0);")]
    #[must_use]
    pub fn any_orthonormal_pair(self) -> (Self, Self) {
        let sign = 1.0f32.copysign(self.z);
        let a = -1.0 / (sign + self.z);
        let b = self.x * self.y * a;
        (
            Vec3::new(1.0 + sign * self.x * self.x * a, sign * b, -sign * self.x),
            Vec3::new(b, sign + self.y * self.y * a, -self.y),
        )
    }
}

impl Vec4 {
    #[doc = doc!(Vec4, "(1, 0, 0, 0).", "assert_eq!(V::X.x, 1.0);")]
    pub const X: Vec4 = Vec4::new(1.0, 0.0, 0.0, 0.0);
    #[doc = doc!(Vec4, "(0, 1, 0, 0).", "assert_eq!(V::Y.y, 1.0);")]
    pub const Y: Vec4 = Vec4::new(0.0, 1.0, 0.0, 0.0);
    #[doc = doc!(Vec4, "(0, 0, 1, 0).", "assert_eq!(V::Z.z, 1.0);")]
    pub const Z: Vec4 = Vec4::new(0.0, 0.0, 1.0, 0.0);
    #[doc = doc!(Vec4, "(0, 0, 0, 1).", "assert_eq!(V::W.w, 1.0);")]
    pub const W: Vec4 = Vec4::new(0.0, 0.0, 0.0, 1.0);

    #[doc = doc!(Vec4, "From its four parts.", "assert_eq!(V::new(1.0, 2.0, 3.0, 4.0).w, 4.0);")]
    #[must_use]
    pub const fn new(x: f32, y: f32, z: f32, w: f32) -> Self {
        Vec4 { x, y, z, w }
    }

    #[doc = doc!(Vec4, "x, y and z.", "assert_eq!(V::ONE.xyz().z, 1.0);")]
    #[must_use]
    pub const fn xyz(self) -> Vec3 {
        Vec3::new(self.x, self.y, self.z)
    }

    #[doc = doc!(Vec4, "Without w.", "assert_eq!(V::W.truncate().length(), 0.0);")]
    #[must_use]
    pub const fn truncate(self) -> Vec3 {
        Vec3::new(self.x, self.y, self.z)
    }
}
