//! Vectors, rotations and matrices, shared by everything that works with space. Names and
//! conventions follow the `glam` crate, so what is written about it applies here: matrices are
//! column by column, rotations are right-handed, and projections map depth to 0..1.
//!
//! All parts are `f32`; positions in the world are `WorldPos`, in `f64`. Sums, products and
//! square roots give the same bits everywhere. Sines, cosines and their inverses are only the
//! same within one build.

mod affine;
mod mat3;
mod mat4;
mod quat;
mod vec;

pub use affine::Affine3;
pub use mat3::Mat3;
pub use mat4::Mat4;
pub use quat::{EulerRot, Quat};
pub use vec::{Vec2, Vec3, Vec4};

#[cfg(test)]
mod tests;
