//! Bodies and shapes as plain data. An entity with a shape and a `Transform` is solid; with a
//! [`RigidBody`] as well it moves.
//!
//! Lengths are metres, masses kilograms and angles radians. The `scale` of a `Transform`
//! stretches boxes, hulls and meshes; spheres and capsules take its largest part.

use valkyrie_core::StableId;
use valkyrie_ecs::{Component, List};

/// Makes a shape move: it falls, is pushed and pushes. A moving body has no `Parent`.
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct RigidBody {
    /// Mass. 0 works it out from the size of the shape and the density.
    #[field(units = "kg", min = 0.0)]
    pub mass: f32,
    /// Used when `mass` is 0.
    #[field(units = "kg/m3", min = 0.001)]
    pub density: f32,
    /// Moved by its `Transform` alone: it pushes other bodies and nothing pushes it.
    pub kinematic: bool,
    /// How fast movement dies down.
    #[field(units = "1/s", min = 0.0)]
    pub linear_damping: f32,
    /// How fast turning dies down.
    #[field(units = "1/s", min = 0.0)]
    pub angular_damping: f32,
    /// Gravity does not act on it.
    pub weightless: bool,
    /// It never goes to sleep, so it costs the same when it lies still.
    pub always_awake: bool,
}

impl Default for RigidBody {
    fn default() -> Self {
        RigidBody {
            mass: 0.0,
            density: 1000.0,
            kinematic: false,
            linear_damping: 0.0,
            angular_damping: 0.05,
            weightless: false,
            always_awake: false,
        }
    }
}

/// Where the weight of a body sits and how hard it is to turn, when its shape alone does not
/// say: a car is heavy low down. Only with a `RigidBody`.
#[derive(Component, Clone, Copy, Default, PartialEq, Debug)]
pub struct MassProperties {
    /// The centre of mass, from the entity's position, before it is turned.
    #[field(units = "m")]
    pub centre: [f32; 3],
    /// Resistance to turning about each of the body's own axes; all three above 0.
    #[field(units = "kg*m2", min = 0.0)]
    pub inertia: [f32; 3],
}

/// How something moves. For a body, physics writes it after each step; write it to set the
/// body going. A game may move things without a `RigidBody` by it too.
#[derive(Component, Clone, Copy, Default, PartialEq, Debug)]
pub struct Velocity {
    /// Of the centre of mass.
    #[field(units = "m/s")]
    pub linear: [f32; 3],
    /// Around each axis.
    #[field(units = "rad/s")]
    pub angular: [f32; 3],
}

/// Directions a moving body cannot go or turn, in the world's axes: a side-on fighter keeps to
/// its plane with `position: [false, false, true]` and `rotation: [true, true, false]`. Not for
/// the pieces of a ragdoll.
///
/// ```
/// use valkyrie_physics::LockedAxes;
///
/// let upright = LockedAxes { rotation: [true, false, true], ..LockedAxes::default() };
/// assert!(upright.rotation[0] && !upright.position[0]);
/// ```
#[derive(Component, Clone, Copy, Default, PartialEq, Debug)]
pub struct LockedAxes {
    /// It cannot move along x, y or z.
    pub position: [bool; 3],
    /// It cannot turn about x, y or z.
    pub rotation: [bool; 3],
}

/// A push applied once, at the next step, then cleared. Set it to kick something, or add to it
/// to sum several pushes. It wakes the body.
#[derive(Component, Clone, Copy, Default, PartialEq, Debug)]
pub struct Impulse {
    /// Change of momentum through the centre of mass.
    #[field(units = "N*s")]
    pub linear: [f32; 3],
    /// Change of turning momentum about the centre of mass.
    #[field(units = "N*m*s")]
    pub angular: [f32; 3],
}

/// Whether a body is at rest. Physics keeps it, so that a scene built again goes on the same.
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct Sleep {
    /// At rest: not simulated until something touches it.
    pub asleep: bool,
    /// Time of stillness left before it may fall asleep.
    #[field(units = "s", min = 0.0)]
    pub time_left: f32,
}

impl Default for Sleep {
    fn default() -> Self {
        Sleep { asleep: false, time_left: 0.4 }
    }
}

/// A solid box.
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct BoxShape {
    /// Half the width, height and depth.
    #[field(units = "m", min = 0.001)]
    pub half: [f32; 3],
    /// From the entity's position to the centre of the box.
    #[field(units = "m")]
    pub offset: [f32; 3],
}

impl Default for BoxShape {
    fn default() -> Self {
        BoxShape { half: [0.5; 3], offset: [0.0; 3] }
    }
}

/// A ball.
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct SphereShape {
    /// From the centre to the surface.
    #[field(units = "m", min = 0.001)]
    pub radius: f32,
    /// From the entity's position to the centre.
    #[field(units = "m")]
    pub offset: [f32; 3],
}

impl Default for SphereShape {
    fn default() -> Self {
        SphereShape { radius: 0.5, offset: [0.0; 3] }
    }
}

/// An upright cylinder with round ends.
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct CapsuleShape {
    /// Of the cylinder and its round ends.
    #[field(units = "m", min = 0.001)]
    pub radius: f32,
    /// Half the length of the cylinder, without the ends.
    #[field(units = "m", min = 0.001)]
    pub half_height: f32,
    /// From the entity's position to the centre.
    #[field(units = "m")]
    pub offset: [f32; 3],
}

impl Default for CapsuleShape {
    fn default() -> Self {
        CapsuleShape { radius: 0.3, half_height: 0.5, offset: [0.0; 3] }
    }
}

/// The smallest solid without dents that holds a set of points. At most 255 corners remain.
#[derive(Component, Clone, Copy, Default, PartialEq, Debug)]
pub struct HullShape {
    /// The points, from the entity's position. At least 4 that do not lie in one plane.
    #[field(units = "m")]
    pub points: List<[f32; 3]>,
}

/// A surface of triangles, for the fixed world only: an entity with it cannot have a
/// [`RigidBody`].
#[derive(Component, Clone, Copy, Default, PartialEq, Debug)]
pub struct MeshShape {
    /// The corners, from the entity's position.
    #[field(units = "m")]
    pub points: List<[f32; 3]>,
    /// Three indices into `points` for each triangle. Seen from the solid side they turn left.
    #[field(units = "1")]
    pub triangles: List<u32>,
}

/// Ground as heights on a grid, for the fixed world only.
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct HeightFieldShape {
    /// Points along x, at least 2.
    #[field(units = "1", min = 2)]
    pub columns: u32,
    /// Points along z, at least 2.
    #[field(units = "1", min = 2)]
    pub rows: u32,
    /// From one point to the next, along x and along z.
    #[field(units = "m", min = 0.001)]
    pub spacing: f32,
    /// `columns * rows` heights, row by row along z, starting at the entity's position.
    #[field(units = "m")]
    pub heights: List<f32>,
}

impl Default for HeightFieldShape {
    fn default() -> Self {
        HeightFieldShape { columns: 2, rows: 2, spacing: 1.0, heights: List::default() }
    }
}

/// What a shape's surface is like. Without it: friction 0.6, bounce 0.1.
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct Surface {
    /// Grip: 0 slides like ice, 1 and above grips like rubber.
    #[field(units = "1", min = 0.0)]
    pub friction: f32,
    /// Bounce: 0 stops dead, 1 comes back as fast as it arrived.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub restitution: f32,
}

impl Default for Surface {
    fn default() -> Self {
        Surface { friction: 0.6, restitution: 0.1 }
    }
}

/// Which other shapes a shape touches. Without it, it is in layer 0 and touches every layer.
#[derive(Component, Clone, Copy, Default, PartialEq, Debug)]
pub struct CollisionLayers {
    /// The layer this shape is in, 0 to 31.
    #[field(units = "1", min = 0, max = 31)]
    pub layer: u32,
    /// One bit for each layer this shape passes through: bit 3 is layer 3.
    #[field(units = "1")]
    pub ignores: u32,
}

/// The shape is not solid; it reports what enters and leaves it. Boxes, spheres, capsules and
/// hulls only.
#[derive(Component, Clone, Copy, Default, PartialEq, Debug)]
pub struct Trigger {}

/// The gravity of the world, or of a part of it. Without any, gravity is 9.81 m/s2 downward.
/// An area with a radius of 0 is everywhere; the others win where they reach, the one with the
/// smallest radius first.
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct GravityArea {
    /// How fast a free body speeds up.
    #[field(units = "m/s2")]
    pub acceleration: [f32; 3],
    /// How far from the entity's position it reaches; 0 for everywhere.
    #[field(units = "m", min = 0.0)]
    pub radius: f32,
}

impl Default for GravityArea {
    fn default() -> Self {
        GravityArea { acceleration: [0.0, -9.81, 0.0], radius: 0.0 }
    }
}

/// A part of the world far from the rest, simulated on its own around its own centre, so that
/// positions stay exact there. Bodies of different areas do not touch. A small game needs
/// none. The entity's position is the area's centre.
#[derive(Component, Clone, Copy, Default, PartialEq, Debug)]
pub struct PhysicsArea {
    /// How far the area reaches; 0 is the area that holds everything outside the others.
    #[field(units = "m", min = 0.0)]
    pub radius: f32,
    /// The area's centre of precision moves with this entity, such as the player.
    pub follow: StableId,
}

/// A person or creature that walks: a capsule that slides along walls, climbs low steps and
/// stands on moving things. Its `Transform` is the middle of the capsule, which rests
/// `half_height + radius` and a 3 cm gap above the ground. It is not a `RigidBody` and has no
/// shape component.
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct Character {
    /// Of the capsule.
    #[field(units = "m", min = 0.05)]
    pub radius: f32,
    /// Half the length of the capsule's cylinder, without the round ends.
    #[field(units = "m", min = 0.001)]
    pub half_height: f32,
    /// Ledges up to this height are walked onto.
    #[field(units = "m", min = 0.0)]
    pub step_height: f32,
    /// Ground steeper than this is not walked up.
    #[field(units = "rad", min = 0.0, max = 1.57)]
    pub slope_limit: f32,
    /// Which way is up for it.
    #[field(units = "1")]
    pub up: [f32; 3],
    /// Its own gravity, against `up`.
    #[field(units = "m/s2")]
    pub gravity: f32,
}

impl Default for Character {
    fn default() -> Self {
        Character {
            radius: 0.3,
            half_height: 0.6,
            step_height: 0.3,
            slope_limit: 0.79,
            up: [0.0, 1.0, 0.0],
            gravity: 9.81,
        }
    }
}

/// What a character is asked to do. Game code and agents write it.
#[derive(Component, Clone, Copy, Default, PartialEq, Debug)]
pub struct CharacterControl {
    /// Where to walk, along the ground. Its part along `up` is ignored.
    #[field(units = "m/s")]
    pub walk: [f32; 3],
    /// Set above 0 to jump at that speed. Cleared once the character has left the ground.
    #[field(units = "m/s", min = 0.0)]
    pub jump: f32,
}

/// Moves a character in place of walking, jumping and gravity, for one tick: physics clears
/// `active` once it has moved. Moves such as swinging set it anew every tick.
#[derive(Component, Clone, Copy, Default, PartialEq, Debug)]
pub struct CharacterMotion {
    /// Use `velocity` at the next step.
    pub active: bool,
    /// The whole velocity, gravity included. Walls still stop it.
    #[field(units = "m/s")]
    pub velocity: [f32; 3],
}

/// What a character is doing. Physics writes it.
#[derive(Component, Clone, Copy, Default, PartialEq, Debug)]
pub struct CharacterState {
    /// Speed along `up`: above 0 rising, below 0 falling.
    #[field(units = "m/s")]
    pub rise: f32,
    /// Standing on something.
    pub grounded: bool,
    /// Its head is against something.
    pub ceiling: bool,
    /// Its side is against something.
    pub wall: bool,
    /// What it stands on.
    pub standing_on: StableId,
    /// How it moved in the last step, after walls and platforms had their say.
    #[field(units = "m/s")]
    pub velocity: [f32; 3],
}
