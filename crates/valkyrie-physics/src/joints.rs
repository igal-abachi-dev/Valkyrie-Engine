//! Joints. A [`Joint`] on an entity of its own holds two bodies together; with no other joint
//! component it holds them rigidly, and one of the others lets them move in one way.
//!
//! The anchors are places on each body, measured from that body's position before it is
//! turned, so that a scene built again has the same joint however the bodies have moved.
//!
//! Angles, distances and speeds are those of the **first** body against the second, or against
//! the world when there is no second one. A positive angle turns the first body
//! counterclockwise, seen looking back along the axis.

use valkyrie_core::StableId;
use valkyrie_ecs::Component;

/// Holds two bodies together.
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct Joint {
    /// The first body.
    pub first: StableId,
    /// The second body; none fixes the first to the world.
    pub second: StableId,
    /// Where the joint is on the first body.
    #[field(units = "m")]
    pub anchor_first: [f32; 3],
    /// Where it is on the second body, or in the world when there is none.
    #[field(units = "m")]
    pub anchor_second: [f64; 3],
    /// How the second body is turned against the first when the joint is at rest.
    #[field(units = "1", min = -1.0, max = 1.0)]
    pub rest_turn: [f32; 4],
    /// The axis of a hinge or a slider, on the first body.
    #[field(units = "1")]
    pub axis: [f32; 3],
    /// Pull that breaks it; 0 never breaks.
    #[field(units = "N", min = 0.0)]
    pub break_force: f32,
    /// Twist that breaks it; 0 never breaks.
    #[field(units = "N*m", min = 0.0)]
    pub break_torque: f32,
    /// The two bodies pass through each other. They touch unless this is set.
    pub no_contact: bool,
    /// Set by physics when it has broken. Clear it to mend it.
    pub broken: bool,
}

impl Default for Joint {
    fn default() -> Self {
        Joint {
            first: StableId::default(),
            second: StableId::default(),
            anchor_first: [0.0; 3],
            anchor_second: [0.0; 3],
            rest_turn: [0.0, 0.0, 0.0, 1.0],
            axis: [1.0, 0.0, 0.0],
            break_force: 0.0,
            break_torque: 0.0,
            no_contact: false,
            broken: false,
        }
    }
}

/// Makes its joint part of a ragdoll: the bodies are solved as one tree that cannot come apart,
/// however hard it is hit (a PhysX articulation).
///
/// `Joint::first` is the piece further out and `Joint::second` the one it hangs from, so every
/// piece hangs from at most one other and the pieces form no ring. With it go `BallJoint`,
/// `HingeJoint` or no other joint component; such a joint cannot break, and neighbouring pieces
/// do not touch. A ragdoll's pieces all move, or all are kinematic, which holds it as separate
/// bodies until they are let go.
///
/// Only the root, the piece that hangs from nothing, has a place and a linear velocity of its
/// own: the others' follow from it and from how the joints are turned. So move or throw a
/// ragdoll by its root, or give any piece an `Impulse`. Turning a piece, or setting its angular
/// velocity, moves its joint.
///
/// ```
/// use valkyrie_ecs::{StableId, World};
/// use valkyrie_physics::{BallJoint, Joint, Ragdoll};
///
/// let mut world = World::new(0);
/// valkyrie_physics::register(&mut world)?;
/// let (head, torso) = (StableId::new(2), StableId::new(1));
/// world.spawn((Joint { first: head, second: torso, ..Joint::default() }, BallJoint { cone: 0.6 }, Ragdoll))?;
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
#[derive(Component, Clone, Copy, Default, PartialEq, Debug)]
pub struct Ragdoll;

/// The joint turns around its axis, like a door or a wheel.
#[derive(Component, Clone, Copy, Default, PartialEq, Debug)]
pub struct HingeJoint {
    /// Smallest angle of the first body from rest. Equal to or above `upper`, the hinge turns
    /// freely.
    #[field(units = "rad")]
    pub lower: f32,
    /// Largest angle.
    #[field(units = "rad")]
    pub upper: f32,
    /// Speed a motor turns the first body at.
    #[field(units = "rad/s")]
    pub motor_speed: f32,
    /// Strength of the motor; 0 for no motor.
    #[field(units = "N*m", min = 0.0)]
    pub motor_torque: f32,
}

/// The joint slides along its axis.
#[derive(Component, Clone, Copy, Default, PartialEq, Debug)]
pub struct SliderJoint {
    /// Smallest way of the first body along the axis. Equal to or above `upper`, it slides
    /// freely.
    #[field(units = "m")]
    pub lower: f32,
    /// Largest way along the axis.
    #[field(units = "m")]
    pub upper: f32,
    /// Speed a motor moves the first body at.
    #[field(units = "m/s")]
    pub motor_speed: f32,
    /// Strength of the motor; 0 for no motor.
    #[field(units = "N", min = 0.0)]
    pub motor_force: f32,
}

/// The joint turns every way, like a shoulder or a rope link.
#[derive(Component, Clone, Copy, Default, PartialEq, Debug)]
pub struct BallJoint {
    /// How far the second body may swing from the axis; 0 swings freely.
    #[field(units = "rad", min = 0.0, max = 3.13)]
    pub cone: f32,
}

/// Makes a [`DistanceJoint`] give: past its distances it pulls back like a spring instead of
/// holding firm. With `min` equal to `max` that distance is the spring's length.
///
/// PhysX can report a small [`Velocity`](crate::Velocity) (under 0.1 m/s in our test) for a
/// weight that hangs still on a spring. Judge rest by its place, not its speed.
///
/// A soft spring's body can also fall asleep a few percent before it gets there (3% at 100 N/m
/// with 1 kg). Set `RigidBody::always_awake` where the resting place has to be exact.
///
/// ```
/// use valkyrie_physics::JointSpring;
///
/// // A 10 kg weight stretches this one 98 mm.
/// let spring = JointSpring { stiffness: 1000.0, damping: 100.0 };
/// assert!(spring.stiffness > 0.0);
/// ```
#[derive(Component, Clone, Copy, Default, PartialEq, Debug)]
pub struct JointSpring {
    /// Pull for each metre past the distance; 0 holds firm as without a spring.
    #[field(units = "N/m", min = 0.0)]
    pub stiffness: f32,
    /// Pull against each metre a second.
    #[field(units = "N*s/m", min = 0.0)]
    pub damping: f32,
}

/// The two anchors stay within a distance of each other, like a chain that may hang slack.
#[derive(Component, Clone, Copy, Default, PartialEq, Debug)]
pub struct DistanceJoint {
    /// Smallest distance.
    #[field(units = "m", min = 0.0)]
    pub min: f32,
    /// Largest distance.
    #[field(units = "m", min = 0.0)]
    pub max: f32,
}
