//! What happened in a physics step. Read them in a system that runs after the step, in
//! `Stage::PostPhysics` or `Stage::Animation`; they are gone when the next tick starts.
//! They arrive in a fixed order, sorted by the entities' IDs.

use std::collections::{BTreeMap, BTreeSet};
use valkyrie_core::{Hasher64, StableId, WorldPos};
use valkyrie_ecs::{FieldKind, Record, Resource};

/// `(a, b, false)` for two shapes, `a` the smaller ID, or `(trigger, other, true)`.
pub(crate) type Pair = (StableId, StableId, bool);

/// Where a body was when it fell asleep: position and rotation, bit for bit.
pub(crate) type Pose = ([f64; 3], [f32; 4]);

/// What a PhysX scene built anew from the World would not know by itself: what touches what,
/// so that a touch is said once when it begins, and where the sleepers lie, so that one which
/// has since been moved is woken.
#[derive(Clone, Default)]
pub(crate) struct Remembered {
    pub(crate) pairs: BTreeSet<Pair>,
    /// Those of them that PhysX has not reported since a side was made: it will not report
    /// their end either, so they are watched until one of them is awake.
    pub(crate) unseen: BTreeSet<Pair>,
    /// With a number for their shape, so that one whose shape is changed is woken too.
    pub(crate) resting: BTreeMap<StableId, (Pose, u64)>,
}

impl Resource for Remembered {
    const NAME: &'static str = "physics.remembered";

    fn hash(&self, hasher: &mut Hasher64) {
        for pairs in [&self.pairs, &self.unseen] {
            hasher.write_u64(pairs.len() as u64);
            for &(a, b, trigger) in pairs {
                hasher.write_u64(a.get());
                hasher.write_u64(b.get());
                hasher.write_u64(u64::from(trigger));
            }
        }
        hasher.write_u64(self.resting.len() as u64);
        for (id, ((position, rotation), shape)) in &self.resting {
            hasher.write_u64(id.get());
            hasher.write_u64(*shape);
            position.iter().for_each(|x| hasher.write_u64(x.to_bits()));
            rotation.iter().for_each(|x| hasher.write_u64(u64::from(x.to_bits())));
        }
    }
}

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
/// An entity taken out of the World says nothing more: no leave follows its enter.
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

// How code that only knows names, such as game code, reads them.

const F32_3: FieldKind = FieldKind::Array(&FieldKind::F32, 3);

fn floats(values: &[f32], out: &mut [u8]) {
    values.iter().zip(out.as_chunks_mut::<4>().0).for_each(|(v, out)| *out = v.to_le_bytes());
}

impl Record for Contact {
    const NAME: &'static str = "Contact";
    const FIELDS: &'static [(&'static str, FieldKind)] = &[
        ("a", FieldKind::Id),
        ("b", FieldKind::Id),
        ("position", FieldKind::Array(&FieldKind::F64, 3)),
        ("normal", F32_3),
        ("impulse", FieldKind::F32),
    ];

    fn put(&self, field: usize, out: &mut [u8]) {
        match field {
            0 => out.copy_from_slice(&self.a.get().to_le_bytes()),
            1 => out.copy_from_slice(&self.b.get().to_le_bytes()),
            2 => {
                let p = [self.position.x, self.position.y, self.position.z];
                p.iter().zip(out.as_chunks_mut::<8>().0).for_each(|(v, out)| *out = v.to_le_bytes());
            }
            3 => floats(&self.normal, out),
            _ => floats(&[self.impulse], out),
        }
    }
}

impl Record for TriggerEvent {
    const NAME: &'static str = "TriggerEvent";
    const FIELDS: &'static [(&'static str, FieldKind)] =
        &[("trigger", FieldKind::Id), ("other", FieldKind::Id), ("entered", FieldKind::Bool)];

    fn put(&self, field: usize, out: &mut [u8]) {
        match field {
            0 => out.copy_from_slice(&self.trigger.get().to_le_bytes()),
            1 => out.copy_from_slice(&self.other.get().to_le_bytes()),
            _ => out[0] = u8::from(self.entered),
        }
    }
}

impl Record for JointBroke {
    const NAME: &'static str = "JointBroke";
    const FIELDS: &'static [(&'static str, FieldKind)] = &[("joint", FieldKind::Id)];

    fn put(&self, _: usize, out: &mut [u8]) {
        out.copy_from_slice(&self.joint.get().to_le_bytes());
    }
}
