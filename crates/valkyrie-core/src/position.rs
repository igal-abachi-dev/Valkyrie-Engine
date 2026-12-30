//! World positions are 64-bit. Physics and drawing work in 32-bit around a local origin.

/// A position in the world, in metres.
///
/// ```
/// use valkyrie_core::{Origin, WorldPos};
///
/// let car = WorldPos::new(100_000.25, 1.5, -3.0);
/// let origin = Origin::near(car);
/// let local = car.to_local(origin);
/// assert_eq!(local, [0.25, 0.5, 0.0]);
/// assert_eq!(WorldPos::from_local(origin, local), car);
/// ```
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct WorldPos {
    /// East, in metres.
    pub x: f64,
    /// Up, in metres.
    pub y: f64,
    /// South, in metres.
    pub z: f64,
}

/// The point that 32-bit positions are relative to. Always whole metres, so that going to
/// local coordinates and back loses nothing.
///
/// The round trip `from_local` then `to_local` returns the same bits for origins within
/// 1,000 km of the world's centre and local values of 1 mm or more (or zero).
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Origin(WorldPos);

impl Origin {
    /// The whole-metre point at or below `position`.
    pub fn near(position: WorldPos) -> Self {
        Origin(WorldPos::new(position.x.floor(), position.y.floor(), position.z.floor()))
    }

    /// Where the origin is.
    pub fn position(self) -> WorldPos {
        self.0
    }
}

impl WorldPos {
    /// Metres along x, y and z.
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        WorldPos { x, y, z }
    }

    /// Relative to `origin`, rounded to 32-bit: about 0.5 mm at 4 km from it.
    pub fn to_local(self, origin: Origin) -> [f32; 3] {
        let o = origin.0;
        [(self.x - o.x) as f32, (self.y - o.y) as f32, (self.z - o.z) as f32]
    }

    /// The world position of a 32-bit position relative to `origin`.
    pub fn from_local(origin: Origin, local: [f32; 3]) -> Self {
        let o = origin.0;
        WorldPos::new(o.x + f64::from(local[0]), o.y + f64::from(local[1]), o.z + f64::from(local[2]))
    }
}
