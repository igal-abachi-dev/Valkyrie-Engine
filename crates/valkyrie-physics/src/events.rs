//! What happened in a physics step. Read them in a system that runs after the step, in
//! `Stage::PostPhysics` or `Stage::Animation`; they are gone when the next tick starts.
//! They arrive in a fixed order, sorted by the entities' IDs.

use valkyrie_core::{StableId, WorldPos};

/// Two shapes began to touch.
///
/// ```
/// use valkyrie_physics::Contact;
///
/// assert_eq!(Contact::default().impulse, 0.0);
/// ```
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Contact {
    /// The one with the smaller ID.
    pub a: StableId,
    /// The other one.
    pub b: StableId,
    /// Where they touch.
    pub position: WorldPos,
    /// A unit vector from `b` to `a`.
    pub normal: [f32; 3],
    /// How hard: the momentum exchanged, in N*s.
    pub impulse: f32,
}

/// Something entered or left a trigger.
///
/// ```
/// use valkyrie_physics::TriggerEvent;
///
/// assert!(!TriggerEvent::default().entered);
/// ```
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct TriggerEvent {
    /// The trigger.
    pub trigger: StableId,
    /// What moved in or out of it.
    pub other: StableId,
    /// True when it went in, false when it came out.
    pub entered: bool,
}

/// A joint broke. Its `Joint::broken` is now set.
///
/// ```
/// use valkyrie_physics::JointBroke;
///
/// assert!(JointBroke::default().joint.is_none());
/// ```
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct JointBroke {
    /// The entity of the joint.
    pub joint: StableId,
}
