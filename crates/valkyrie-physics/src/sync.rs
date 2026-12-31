//! The World owns the state; PhysX holds a copy. Each step: what changed in the World goes to
//! PhysX, PhysX steps, and what moved comes back.
//!
//! Everything is created in `StableId` order, so that a scene built again from the same World
//! is the same scene.

use crate::components::*;
use crate::events::{Contact, JointBroke, Pair, Remembered, TriggerEvent};
use crate::ffi;
use crate::joints::{BallJoint, DistanceJoint, HingeJoint, Joint, JointSpring, Ragdoll, SliderJoint};
use crate::scene::Scene;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use valkyrie_core::{Error, Hasher64, Origin, Quat, Result, StableId, ThreadPool, Vec3, WorldPos};
use valkyrie_ecs::{Changed, Component, Events, Stores, With, Without, World};
use valkyrie_scene::{GlobalTransform, Parent, Transform};

/// A scene's origin moves to what it follows once that is this far away, in metres.
const SHIFT_AT: f64 = 2000.0;
const GRAVITY: [f32; 3] = [0.0, -9.81, 0.0];

#[derive(Clone, Copy, PartialEq)]
enum Geometry {
    Box(BoxShape),
    Sphere(SphereShape),
    Capsule(CapsuleShape),
    Hull(HullShape),
    Mesh(MeshShape),
    HeightField(HeightFieldShape),
}

/// What a body is made of. A change to any of it makes the body again.
#[derive(Clone, Copy, PartialEq)]
struct Make {
    geometry: Geometry,
    scale: [f32; 3],
    body: Option<RigidBody>,
    mass: MassProperties,
    locks: LockedAxes,
    surface: Surface,
    layers: CollisionLayers,
    trigger: bool,
    limb: Option<Limb>,
}

/// A shape of a child without a body of its own: one more shape of the body above it.
#[derive(Clone, Copy, PartialEq)]
struct Part {
    id: StableId,
    geometry: Geometry,
    /// In the world: the body's size times its own.
    scale: [f32; 3],
    /// On the body.
    position: [f32; 3],
    rotation: [f32; 4],
    surface: Surface,
    layers: CollisionLayers,
}

/// What the World held for a body when PhysX last agreed with it.
#[derive(Clone, Copy, PartialEq, Default)]
struct Held {
    position: [f64; 3],
    rotation: [f32; 4],
    velocity: Velocity,
    sleep: Sleep,
}

struct Wanted {
    id: StableId,
    make: Make,
    held: Held,
    /// Its further shapes, in the order of their IDs. A change to them makes the body again.
    parts: Vec<Part>,
}

pub(crate) struct Tracked {
    id: StableId,
    handle: i32,
    make: Make,
    parts: Vec<Part>,
    held: Held,
    /// Set while a gravity area other than the world's acts on it.
    local_gravity: Option<[f32; 3]>,
}

/// A piece of a ragdoll: which one, and what it hangs by. The root hangs by nothing.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Limb {
    root: StableId,
    hangs: Option<Hang>,
}

/// The joint entity a piece hangs by.
#[derive(Clone, Copy, PartialEq)]
struct Hang {
    id: StableId,
    joint: Joint,
    hinge: Option<HingeJoint>,
    ball: Option<BallJoint>,
}

fn not_a_ragdoll(id: StableId, message: &str, fix: &str) -> Error {
    wrong("physics.bad_ragdoll", id, message.into(), fix)
}

/// Marks the bodies that the `Ragdoll` joints hold together as pieces of ragdolls.
fn ragdolls(world: &mut World, wanted: &mut [Wanted]) -> Result<()> {
    let mut joints: Vec<(Hang, bool)> = Vec::new();
    world
        .query_filtered::<(StableId, &Joint, Option<&HingeJoint>, Option<&BallJoint>, Option<&SliderJoint>, Option<&DistanceJoint>), With<Ragdoll>>()?
        .for_each_page(|(ids, found, hinges, balls, sliders, distances)| {
            for row in 0..ids.len() {
                let hang = Hang {
                    id: ids[row],
                    joint: found[row],
                    hinge: hinges.as_ref().map(|x| x[row]),
                    ball: balls.as_ref().map(|x| x[row]),
                };
                joints.push((hang, sliders.is_some() || distances.is_some()));
            }
        });
    joints.sort_by_key(|j| j.0.id);
    let index = |wanted: &[Wanted], id: StableId| wanted.binary_search_by_key(&id, |w| w.id).ok();
    // By piece: the joint it hangs by and the piece above it.
    let mut hung: BTreeMap<StableId, (Hang, StableId)> = BTreeMap::new();
    for (hang, other_kind) in joints {
        let Hang { id, joint, hinge, ball } = hang;
        if joint.broken {
            continue;
        }
        if other_kind || (hinge.is_some() && ball.is_some()) {
            let message = "a ragdoll's joint is a ball, a hinge or fixed";
            return Err(not_a_ragdoll(id, message, "keep BallJoint or HingeJoint, or neither"));
        }
        if joint.break_force > 0.0 || joint.break_torque > 0.0 {
            let message = "a ragdoll's joint cannot break";
            return Err(not_a_ragdoll(id, message, "set break_force and break_torque to 0, or remove Ragdoll"));
        }
        if joint.first.is_none() || joint.second.is_none() || joint.first == joint.second {
            let message = "a ragdoll's joint holds two different pieces";
            return Err(not_a_ragdoll(id, message, "set Joint.first and Joint.second"));
        }
        let mut here = true;
        for end in [joint.first, joint.second] {
            if index(wanted, end).is_none() {
                if world.entity(end).is_some() {
                    let message = "a ragdoll's piece has no shape";
                    return Err(not_a_ragdoll(id, message, "join entities that have a shape and a RigidBody"));
                }
                // A piece that no longer exists takes its joints with it.
                here = false;
            }
        }
        if here && hung.insert(joint.first, (hang, joint.second)).is_some() {
            let message = "a piece of a ragdoll hangs by two joints";
            return Err(not_a_ragdoll(id, message, "let each piece be `Joint.first` of one Ragdoll joint"));
        }
    }
    // Up from each piece to its root.
    let mut roots: BTreeMap<StableId, StableId> = BTreeMap::new();
    for (&piece, (hang, _)) in &hung {
        let (mut at, mut steps) = (piece, 0);
        while let Some(&(_, above)) = hung.get(&at) {
            at = above;
            steps += 1;
            if steps > hung.len() {
                return Err(not_a_ragdoll(hang.id, "the joints of this ragdoll form a ring", "remove one of them"));
            }
        }
        roots.insert(piece, at);
        roots.insert(at, at);
    }
    // By root: how many pieces there are, and how many of them are held.
    let mut held: BTreeMap<StableId, (usize, usize)> = BTreeMap::new();
    for (&piece, &root) in &roots {
        let w = &wanted[index(wanted, piece).expect("checked above")];
        let Some(body) = w.make.body else {
            return Err(not_a_ragdoll(piece, "a ragdoll's piece is part of the fixed world", "give it a RigidBody"));
        };
        if w.make.locks != LockedAxes::default() {
            let message = "a ragdoll's piece cannot have locked axes";
            return Err(not_a_ragdoll(piece, message, "remove LockedAxes, or take the piece out of the Ragdoll"));
        }
        let count = held.entry(root).or_default();
        count.0 += 1;
        count.1 += usize::from(body.kinematic);
    }
    for (&root, &(pieces, kinematic)) in &held {
        if kinematic != 0 && kinematic != pieces {
            let message = "some pieces of this ragdoll are kinematic and some are not";
            return Err(not_a_ragdoll(root, message, "set RigidBody.kinematic the same on all of them"));
        }
    }
    for (piece, root) in roots {
        if held[&root].1 == 0 {
            let at = index(wanted, piece).expect("checked above");
            wanted[at].make.limb = Some(Limb { root, hangs: hung.get(&piece).map(|h| h.0) });
        }
    }
    Ok(())
}

/// The pieces of the ragdoll of `root` as positions in `wanted`, every piece after the one above it.
fn tree(wanted: &[Wanted], root: StableId) -> Vec<usize> {
    let mut below: BTreeMap<StableId, Vec<usize>> = BTreeMap::new();
    let mut order = Vec::new();
    for (at, w) in wanted.iter().enumerate() {
        match w.make.limb {
            Some(limb) if limb.root == root => match limb.hangs {
                Some(hang) => below.entry(hang.joint.second).or_default().push(at),
                None => order.push(at),
            },
            _ => {}
        }
    }
    let mut next = 0;
    while next < order.len() {
        let children = below.remove(&wanted[order[next]].id).unwrap_or_default();
        order.extend(children);
        next += 1;
    }
    order
}

#[derive(Clone, Copy, PartialEq)]
struct JointMake {
    joint: Joint,
    hinge: Option<HingeJoint>,
    slider: Option<SliderJoint>,
    ball: Option<BallJoint>,
    distance: Option<DistanceJoint>,
    spring: Option<JointSpring>,
}

struct TrackedJoint {
    handle: i32,
    area: StableId,
    make: JointMake,
}

/// One PhysX scene: an area of the world with its own origin.
pub(crate) struct Area {
    pub scene: Scene,
    pub origin: Origin,
    gravity: [f32; 3],
    /// By handle.
    pub(crate) bodies: Vec<Option<Tracked>>,
}

impl Area {
    /// The gravity the step gives the body with this handle.
    pub(crate) fn gravity_of(&self, handle: i32) -> [f32; 3] {
        let Some(Some(tracked)) = self.bodies.get(handle as usize) else { return [0.0; 3] };
        match tracked.local_gravity {
            Some(local) => local,
            None if tracked.make.body.is_some_and(|b| b.weightless) => [0.0; 3],
            None => self.gravity,
        }
    }
}

/// Everything PhysX holds. Dropped whole, and built again from the World.
pub(crate) struct Cache {
    /// By the area's ID; no ID for the world outside every area.
    pub(crate) areas: BTreeMap<StableId, Area>,
    pub(crate) bodies: BTreeMap<StableId, (StableId, i32)>,
    joints: BTreeMap<StableId, TrackedJoint>,
    pub(crate) characters: crate::character::Characters,
    /// What the World asked for at the last copy, in ID order.
    wanted: Vec<Wanted>,
    /// Parts, and what they hang by up to their body: moving one of these moves a shape on a body.
    chain: BTreeSet<StableId>,
    /// When the last copy was made, if it was finished.
    seen: Option<Seen>,
    /// Bodies taken out since the last step: what they touched is over.
    pub(crate) gone: BTreeSet<StableId>,
    /// Bodies the World has moved, pushed, woken or put to sleep since the last step.
    stirred: BTreeSet<StableId>,
    /// No step yet: the scene has just been built from the World.
    fresh: bool,
}

impl Cache {
    pub fn new() -> Self {
        Cache {
            areas: BTreeMap::new(),
            bodies: BTreeMap::new(),
            joints: BTreeMap::new(),
            characters: Default::default(),
            wanted: Vec::new(),
            chain: BTreeSet::new(),
            seen: None,
            gone: BTreeSet::new(),
            stirred: BTreeSet::new(),
            fresh: true,
        }
    }

    fn remove_joint(&mut self, id: StableId) {
        if let Some(joint) = self.joints.remove(&id)
            && let Some(area) = self.areas.get_mut(&joint.area)
        {
            area.scene.remove_joint(joint.handle);
        }
    }

    fn remove_joints_of(&mut self, id: StableId) {
        let joined: Vec<StableId> = (self.joints.iter())
            .filter(|(_, j)| j.make.joint.first == id || j.make.joint.second == id)
            .map(|(&j, _)| j)
            .collect();
        joined.into_iter().for_each(|j| self.remove_joint(j));
    }

    /// Whether PhysX has a body or a controller for this entity.
    fn holds(&self, id: StableId) -> bool {
        self.bodies.contains_key(&id) || self.characters.has(id)
    }

    fn remove_body(&mut self, id: StableId) {
        // Its joints go first: PhysX must not hold a joint to a body that is gone.
        self.remove_joints_of(id);
        self.gone.insert(id);
        if let Some((area, handle)) = self.bodies.remove(&id)
            && let Some(area) = self.areas.get_mut(&area)
        {
            area.scene.remove_body(handle);
            area.bodies[handle as usize] = None;
        }
    }

    /// The scene of an area, made when something is first put in it, centred near `near`.
    pub(crate) fn area(
        &mut self,
        key: StableId,
        places: &Places,
        pool: Option<Arc<ThreadPool>>,
        near: [f64; 3],
    ) -> Result<&mut Area> {
        Ok(match self.areas.entry(key) {
            Entry::Occupied(found) => found.into_mut(),
            Entry::Vacant(free) => free.insert(Area {
                scene: Scene::new(places.gravity, pool)?,
                origin: Origin::near(WorldPos::new(near[0], near[1], near[2])),
                gravity: places.gravity,
                bodies: Vec::new(),
            }),
        })
    }

    pub(crate) fn tracked(&mut self, id: StableId) -> Option<(&mut Area, i32)> {
        let &(area, handle) = self.bodies.get(&id)?;
        Some((self.areas.get_mut(&area)?, handle))
    }
}

/// The parts of the world that areas of physics and of gravity cover.
pub(crate) struct Places {
    /// Areas with a radius, smallest first: ID, centre, radius.
    areas: Vec<(StableId, [f64; 3], f64)>,
    /// What each area's origin follows.
    follow: BTreeMap<StableId, StableId>,
    gravity: [f32; 3],
    /// Gravity areas with a radius, smallest first: centre, radius, acceleration.
    local: Vec<([f64; 3], f64, [f32; 3])>,
}

fn inside(centre: [f64; 3], radius: f64, at: [f64; 3]) -> bool {
    let d: [f64; 3] = std::array::from_fn(|i| at[i] - centre[i]);
    d[0] * d[0] + d[1] * d[1] + d[2] * d[2] <= radius * radius
}

impl Places {
    pub(crate) fn read(world: &mut World) -> Result<Self> {
        let mut places = Places { areas: Vec::new(), follow: BTreeMap::new(), gravity: GRAVITY, local: Vec::new() };
        let mut areas: Vec<(StableId, [f64; 3], PhysicsArea)> = Vec::new();
        world.query::<(StableId, &Transform, &PhysicsArea)>()?.for_each_page(|(ids, at, area)| {
            areas.extend(ids.iter().zip(at.iter().zip(area)).map(|(&id, (t, a))| (id, t.position, *a)));
        });
        areas.sort_by_key(|a| a.0);
        for (id, centre, area) in areas {
            let key = if area.radius > 0.0 { id } else { StableId::default() };
            if area.radius > 0.0 {
                places.areas.push((id, centre, f64::from(area.radius)));
            }
            places.follow.insert(key, area.follow);
        }
        places.areas.sort_by(|a, b| a.2.total_cmp(&b.2).then(a.0.cmp(&b.0)));

        let mut gravity: Vec<(StableId, [f64; 3], GravityArea)> = Vec::new();
        world.query::<(StableId, &Transform, &GravityArea)>()?.for_each_page(|(ids, at, area)| {
            gravity.extend(ids.iter().zip(at.iter().zip(area)).map(|(&id, (t, a))| (id, t.position, *a)));
        });
        gravity.sort_by(|a, b| a.2.radius.total_cmp(&b.2.radius).then(a.0.cmp(&b.0)));
        let mut everywhere = None;
        for (_, centre, area) in gravity {
            if area.radius > 0.0 {
                places.local.push((centre, f64::from(area.radius), area.acceleration));
            } else {
                everywhere.get_or_insert(area.acceleration);
            }
        }
        places.gravity = everywhere.unwrap_or(GRAVITY);
        Ok(places)
    }

    pub(crate) fn area_of(&self, at: [f64; 3]) -> StableId {
        self.areas.iter().find(|a| inside(a.1, a.2, at)).map_or(StableId::default(), |a| a.0)
    }

    pub(crate) fn gravity_at(&self, at: [f64; 3]) -> [f32; 3] {
        self.local.iter().find(|a| inside(a.0, a.1, at)).map_or(self.gravity, |a| a.2)
    }
}

fn wrong(code: &'static str, id: StableId, message: String, fix: &str) -> Error {
    Error::new(code, message, fix).with_entity(id)
}

/// Adds `Velocity` and `Sleep` to moving bodies that do not have them yet, in ID order.
fn complete(world: &mut World) -> Result<()> {
    let mut lacking: Vec<(StableId, bool, bool)> = Vec::new();
    world.query_filtered::<(StableId, &RigidBody), Without<Velocity>>()?.for_each_page(|(ids, bodies)| {
        lacking.extend(ids.iter().zip(bodies).filter(|(_, b)| !b.kinematic).map(|(&id, _)| (id, true, false)));
    });
    world.query_filtered::<(StableId, &RigidBody), Without<Sleep>>()?.for_each_page(|(ids, bodies)| {
        lacking.extend(ids.iter().zip(bodies).filter(|(_, b)| !b.kinematic).map(|(&id, _)| (id, false, true)));
    });
    lacking.sort_unstable();
    for (id, velocity, sleep) in lacking {
        let Some(entity) = world.entity(id) else { continue };
        if velocity {
            world.insert(entity, Velocity::default())?;
        }
        if sleep {
            world.insert(entity, Sleep::default())?;
        }
    }
    Ok(())
}

macro_rules! gather {
    ($world:ident, $wanted:ident, $parented:ident, $shape:ty, $variant:ident) => {
        $world
            .query::<(
                StableId,
                &Transform,
                &$shape,
                Option<&RigidBody>,
                Option<&Velocity>,
                Option<&Sleep>,
                Option<&Surface>,
                Option<&CollisionLayers>,
                Option<&Trigger>,
            )>()?
            .for_each_page(|(ids, at, shapes, bodies, velocities, sleeps, surfaces, layers, triggers)| {
                for row in 0..ids.len() {
                    let id = ids[row];
                    let (position, rotation, scale) = match $parented.get(&id) {
                        Some(g) => (g.position, g.rotation, g.scale),
                        None => (at[row].position, at[row].rotation, at[row].scale),
                    };
                    $wanted.push(Wanted {
                        id,
                        parts: Vec::new(),
                        make: Make {
                            geometry: Geometry::$variant(shapes[row]),
                            scale,
                            body: bodies.as_ref().map(|b| b[row]),
                            mass: MassProperties::default(),
                            locks: LockedAxes::default(),
                            surface: surfaces.as_ref().map_or_else(Surface::default, |s| s[row]),
                            layers: layers.as_ref().map_or_else(CollisionLayers::default, |l| l[row]),
                            trigger: triggers.is_some(),
                            limb: None,
                        },
                        held: Held {
                            position,
                            rotation,
                            velocity: velocities.as_ref().map_or_else(Velocity::default, |v| v[row]),
                            sleep: sleeps.as_ref().map_or_else(Sleep::default, |s| s[row]),
                        },
                    });
                }
            });
    };
}

/// Where a part is on its body: the places of the entities between them, one on the other.
/// `hung` holds the places from the part up to, but without, the body.
fn on_body(hung: &[Transform], body_scale: [f32; 3]) -> ([f32; 3], [f32; 4], [f32; 3]) {
    let (mut position, mut rotation, mut scale) = (Vec3::ZERO, Quat::IDENTITY, Vec3::from(body_scale));
    for place in hung.iter().rev() {
        let local = Vec3::from(place.position.map(|x| x as f32));
        position += rotation * (scale * local);
        rotation = (rotation * Quat::from_array(place.rotation)).normalize();
        scale *= Vec3::from(place.scale);
    }
    (position.to_array(), rotation.to_array(), scale.to_array())
}

/// Takes the shapes of children without a body of their own out of `wanted` and gives each to
/// the nearest body above it. Returns the entities whose places those shapes hang by.
fn join_parts(world: &mut World, wanted: &mut Vec<Wanted>) -> Result<BTreeSet<StableId>> {
    let mut chain = BTreeSet::new();
    // The bodies above, by the position of the part in `wanted`.
    let mut found: Vec<(usize, StableId, Vec<StableId>)> = Vec::new();
    for (at, w) in wanted.iter().enumerate() {
        // A body is on its own, and a sensor is a thing of its own that rides along.
        if w.make.body.is_some() || w.make.trigger {
            continue;
        }
        let (mut id, mut hung) = (w.id, Vec::new());
        while let Some(entity) = world.entity(id) {
            let Some(parent) = world.get::<Parent>(entity) else { break };
            // More steps than there are entities is a loop, which the scene reports.
            if hung.len() > world.len() {
                break;
            }
            hung.push(id);
            id = parent.entity;
            if world.entity(id).is_some_and(|e| world.get::<RigidBody>(e).is_some()) {
                found.push((at, id, hung));
                break;
            }
        }
    }
    let mut taken = BTreeSet::new();
    for (at, body, hung) in found {
        let Ok(owner) = wanted.binary_search_by_key(&body, |w| w.id) else {
            let message = "shapes hang on it, and it has a body but no shape of its own".into();
            let fix = "give the body a shape, or move one of its children's shapes to it";
            return Err(wrong("physics.no_shape", body, message, fix));
        };
        let places: Vec<Transform> =
            (hung.iter()).filter_map(|&i| world.entity(i).and_then(|e| world.get::<Transform>(e)).copied()).collect();
        let (position, rotation, scale) = on_body(&places, wanted[owner].make.scale);
        let part = &wanted[at];
        let entity = world.entity(part.id).expect("just read");
        // What a part does not say for itself is as its body has it.
        let surface = world.get::<Surface>(entity).map_or(wanted[owner].make.surface, |s| *s);
        let layers = world.get::<CollisionLayers>(entity).map_or(wanted[owner].make.layers, |l| *l);
        let made = Part { id: part.id, geometry: part.make.geometry, scale, position, rotation, surface, layers };
        wanted[owner].parts.push(made);
        chain.extend(hung);
        taken.insert(at);
    }
    let mut at = 0;
    wanted.retain(|_| {
        at += 1;
        !taken.contains(&(at - 1))
    });
    Ok(chain)
}

/// Every body, in ID order, and the entities that the shapes of their parts hang by.
fn wanted(world: &mut World) -> Result<(Vec<Wanted>, BTreeSet<StableId>)> {
    let mut parented: BTreeMap<StableId, GlobalTransform> = BTreeMap::new();
    world.query_filtered::<(StableId, &GlobalTransform), With<Parent>>()?.for_each_page(|(ids, at)| {
        parented.extend(ids.iter().copied().zip(at.iter().copied()));
    });
    let mut wanted = Vec::new();
    gather!(world, wanted, parented, BoxShape, Box);
    gather!(world, wanted, parented, SphereShape, Sphere);
    gather!(world, wanted, parented, CapsuleShape, Capsule);
    gather!(world, wanted, parented, HullShape, Hull);
    gather!(world, wanted, parented, MeshShape, Mesh);
    gather!(world, wanted, parented, HeightFieldShape, HeightField);
    wanted.sort_by_key(|w| w.id);
    world.query::<(StableId, &MassProperties)>()?.for_each_page(|(ids, all)| {
        for (id, mass) in ids.iter().zip(all) {
            if let Ok(found) = wanted.binary_search_by_key(id, |w| w.id) {
                wanted[found].make.mass = *mass;
            }
        }
    });
    if let Some(two) = wanted.windows(2).find(|w| w[0].id == w[1].id) {
        let message = "it has two shapes".into();
        return Err(wrong("physics.two_shapes", two[0].id, message, "give each shape an entity of its own"));
    }
    world.query::<(StableId, &LockedAxes)>()?.for_each_page(|(ids, all)| {
        for (id, locks) in ids.iter().zip(all) {
            if let Ok(found) = wanted.binary_search_by_key(id, |w| w.id) {
                wanted[found].make.locks = *locks;
            }
        }
    });
    let chain = join_parts(world, &mut wanted)?;
    for w in &wanted {
        check(w, parented.contains_key(&w.id))?;
    }
    Ok((wanted, chain))
}

fn check(w: &Wanted, parented: bool) -> Result<()> {
    let moves = w.make.body.is_some_and(|b| !b.kinematic);
    if moves && parented {
        let message = "a moving body hangs on a parent".into();
        return Err(wrong("physics.parented_body", w.id, message, "remove its Parent, or make it kinematic"));
    }
    let flat = |g: &Geometry| matches!(g, Geometry::Mesh(_) | Geometry::HeightField(_));
    let moving = std::iter::once((w.id, &w.make.geometry)).chain(w.parts.iter().map(|p| (p.id, &p.geometry)));
    if w.make.body.is_some()
        && let Some((id, _)) = moving.into_iter().find(|(_, geometry)| flat(geometry))
    {
        let message = "a mesh or a height field can only be part of the fixed world".into();
        return Err(wrong("physics.mesh_moves", id, message, "remove its RigidBody, or use a box or a hull"));
    }
    let finite = w.held.position.iter().all(|x| x.is_finite())
        && w.held.rotation.iter().chain(&w.held.velocity.linear).chain(&w.held.velocity.angular).all(|x| x.is_finite());
    if !finite {
        let message = "its place or speed is not a number".into();
        return Err(wrong("physics.not_finite", w.id, message, "set its Transform and Velocity to real numbers"));
    }
    Ok(())
}

/// When the World was last copied, and how many entities had each component then.
#[derive(Clone, PartialEq)]
struct Seen {
    stamp: u64,
    counts: Vec<usize>,
}

/// Calls `$each` with every component a body is made of, and with whether it is one of joints.
macro_rules! read_by_physics {
    ($each:ident) => {
        $each!(
            Transform,
            GlobalTransform,
            Parent,
            RigidBody,
            Velocity,
            Sleep,
            Surface,
            CollisionLayers,
            Trigger,
            MassProperties,
            LockedAxes,
            BoxShape,
            SphereShape,
            CapsuleShape,
            HullShape,
            MeshShape,
            HeightFieldShape,
            Joint,
            HingeJoint,
            SliderJoint,
            BallJoint,
            DistanceJoint,
            JointSpring,
            Ragdoll
        )
    };
}

fn counts(world: &mut World) -> Result<Vec<usize>> {
    macro_rules! count {
        ($($c:ty),*) => {
            vec![$(world.query::<&$c>()?.len()),*]
        };
    }
    Ok(read_by_physics!(count))
}

/// What one entity with a shape asks for, read on its own: the same as `wanted` gives.
fn wanted_one(world: &World, id: StableId) -> Option<(Wanted, bool)> {
    let entity = world.entity(id)?;
    let geometry = (world.get::<BoxShape>(entity).map(|&s| Geometry::Box(s)))
        .or_else(|| world.get::<SphereShape>(entity).map(|&s| Geometry::Sphere(s)))
        .or_else(|| world.get::<CapsuleShape>(entity).map(|&s| Geometry::Capsule(s)))
        .or_else(|| world.get::<HullShape>(entity).map(|&s| Geometry::Hull(s)))
        .or_else(|| world.get::<MeshShape>(entity).map(|&s| Geometry::Mesh(s)))
        .or_else(|| world.get::<HeightFieldShape>(entity).map(|&s| Geometry::HeightField(s)))?;
    let own = world.get::<Transform>(entity)?;
    let parented = world.get::<Parent>(entity).and_then(|_| world.get::<GlobalTransform>(entity));
    let (position, rotation, scale) = match parented {
        Some(g) => (g.position, g.rotation, g.scale),
        None => (own.position, own.rotation, own.scale),
    };
    let make = Make {
        geometry,
        scale,
        body: world.get::<RigidBody>(entity).copied(),
        mass: world.get::<MassProperties>(entity).copied().unwrap_or_default(),
        locks: world.get::<LockedAxes>(entity).copied().unwrap_or_default(),
        surface: world.get::<Surface>(entity).copied().unwrap_or_default(),
        layers: world.get::<CollisionLayers>(entity).copied().unwrap_or_default(),
        trigger: world.get::<Trigger>(entity).is_some(),
        limb: None,
    };
    let held = Held {
        position,
        rotation,
        velocity: world.get::<Velocity>(entity).copied().unwrap_or_default(),
        sleep: world.get::<Sleep>(entity).copied().unwrap_or_default(),
    };
    Some((Wanted { id, make, held, parts: Vec::new() }, parented.is_some()))
}

/// Which entries of the last copy to bring up to date, if all that happened since is that
/// places, speeds or sleep changed. None when anything else may have, and then the World is
/// read as a whole. It costs as much as what changed, not as much as there is.
fn only_moved(world: &mut World, cache: &Cache, seen: &Seen) -> Result<Option<Vec<(usize, Held)>>> {
    if counts(world)? != seen.counts {
        return Ok(None);
    }
    let since = seen.stamp;
    macro_rules! joints_changed {
        ($($c:ty),*) => {
            false $(|| !world.query_since::<StableId, Changed<$c>>(since)?.is_empty())*
        };
    }
    // A new parent can hang a shape on a body, or take it off one, also through shapeless nodes.
    if joints_changed!(Joint, HingeJoint, SliderJoint, BallJoint, DistanceJoint, JointSpring, Ragdoll, Parent) {
        return Ok(None);
    }
    if !cache.chain.is_empty() {
        let mut hung = false;
        world.query_since::<StableId, Changed<Transform>>(since)?.for_each_page(|ids| {
            hung = hung || ids.iter().any(|id| cache.chain.contains(id));
        });
        if hung {
            return Ok(None);
        }
    }
    let mut dirty: Vec<StableId> = Vec::new();
    macro_rules! gather_changed {
        ($($c:ty),*) => {
            $(world.query_since::<StableId, Changed<$c>>(since)?.for_each_page(|ids| dirty.extend(ids));)*
        };
    }
    gather_changed!(RigidBody, Velocity, Sleep, Surface, CollisionLayers, Trigger, MassProperties, LockedAxes);
    gather_changed!(BoxShape, SphereShape, CapsuleShape, HullShape, MeshShape, HeightFieldShape);
    // Places also change on things physics knows nothing of; only those with a shape are asked for.
    macro_rules! gather_placed {
        ($($shape:ty),*) => {
            $(
                world
                    .query_since::<StableId, (With<$shape>, Changed<Transform>)>(since)?
                    .for_each_page(|ids| dirty.extend(ids));
                // A part is carried by its body every tick, which changes nothing about it.
                world
                    .query_since::<StableId, (With<$shape>, With<Parent>, Changed<GlobalTransform>)>(since)?
                    .for_each_page(|ids| dirty.extend(ids.iter().filter(|id| !cache.chain.contains(id))));
            )*
        };
    }
    gather_placed!(BoxShape, SphereShape, CapsuleShape, HullShape, MeshShape, HeightFieldShape);
    dirty.sort_unstable();
    dirty.dedup();
    // Past this, reading the World as a whole is quicker than reading one entity at a time.
    if dirty.len() > cache.wanted.len() / 4 {
        return Ok(None);
    }

    if dirty.iter().any(|id| cache.chain.contains(id)) {
        return Ok(None);
    }
    let mut moved = Vec::new();
    for id in dirty {
        let at = cache.wanted.binary_search_by_key(&id, |w| w.id);
        match (wanted_one(world, id), at) {
            (None, Err(_)) => {}
            (Some((mut now, parented)), Ok(at)) => {
                let was = &cache.wanted[at];
                now.make.limb = was.make.limb;
                if now.make != was.make {
                    return Ok(None);
                }
                check(&now, parented)?;
                if now.held != was.held {
                    moved.push((at, now.held));
                }
            }
            _ => return Ok(None),
        }
    }
    Ok(Some(moved))
}

/// Tells PhysX that the World now holds `held` for a body it has.
fn follow_world(cache: &mut Cache, id: StableId, held: Held) {
    let Some(&(key, handle)) = cache.bodies.get(&id) else { return };
    let area = cache.areas.get_mut(&key).expect("a tracked body's area exists");
    let tracked = area.bodies[handle as usize].as_mut().expect("in step with `bodies`");
    let was = tracked.held;
    if was == held {
        return;
    }
    tracked.held = held;
    cache.stirred.insert(id);
    let kinematic = tracked.make.body.is_some_and(|b| b.kinematic);
    let origin = area.origin;
    if was.position != held.position || was.rotation != held.rotation {
        let pose = local_pose(origin, held.position, held.rotation);
        if kinematic {
            area.scene.set_target(handle, &pose);
        } else {
            area.scene.set_pose(handle, &pose);
        }
    }
    if was.velocity != held.velocity {
        area.scene.set_velocity(handle, held.velocity.linear, held.velocity.angular);
    }
    if was.sleep != held.sleep {
        area.scene.set_sleep(handle, held.sleep.asleep, held.sleep.time_left, false);
    }
}

fn local_pose(origin: Origin, position: [f64; 3], rotation: [f32; 4]) -> ffi::Pose {
    let position = WorldPos::new(position[0], position[1], position[2]).to_local(origin);
    ffi::Pose { position, rotation }
}

pub(crate) fn world_position(origin: Origin, local: [f32; 3]) -> [f64; 3] {
    let at = WorldPos::from_local(origin, local);
    [at.x, at.y, at.z]
}

/// The points, triangles and heights a shape points into. Kept until the shim has copied them.
type Lists = (Vec<[f32; 3]>, Vec<u32>, Vec<f32>);

/// A shape as PhysX takes it, of the size the entity has in the world. What it points to lives
/// as long as the lists that come with it.
fn shape_of(world: &World, id: StableId, geometry: Geometry, scale: [f32; 3]) -> Result<(ffi::Shape, Lists)> {
    let scale = scale.map(f32::abs);
    let largest = scale[0].max(scale[1]).max(scale[2]);
    let stretch = |v: [f32; 3]| [v[0] * scale[0], v[1] * scale[1], v[2] * scale[2]];
    let mut shape = ffi::Shape {
        kind: ffi::BOX,
        half: [0.0; 3],
        radius: 0.0,
        half_height: 0.0,
        offset: [0.0; 3],
        points: std::ptr::null(),
        point_count: 0,
        indices: std::ptr::null(),
        index_count: 0,
        heights: std::ptr::null(),
        columns: 0,
        rows: 0,
        spacing: 0.0,
    };
    let bad = |message: &str, fix: &str| wrong("physics.bad_shape", id, message.into(), fix);
    let positive = |v: &[f32]| v.iter().all(|x| x.is_finite() && *x > 0.0);
    let (mut points, mut indices, mut heights) = (Vec::<[f32; 3]>::new(), Vec::<u32>::new(), Vec::<f32>::new());
    let stores = world.stores();
    match geometry {
        Geometry::Box(b) => {
            shape.half = stretch(b.half);
            shape.offset = stretch(b.offset);
            if !positive(&shape.half) {
                return Err(bad("a box needs three sizes above 0", "set BoxShape.half and Transform.scale"));
            }
        }
        Geometry::Sphere(s) => {
            (shape.kind, shape.radius, shape.offset) = (ffi::SPHERE, s.radius * largest, stretch(s.offset));
            if !positive(&[shape.radius]) {
                return Err(bad("a sphere needs a radius above 0", "set SphereShape.radius"));
            }
        }
        Geometry::Capsule(c) => {
            (shape.kind, shape.radius, shape.half_height) = (ffi::CAPSULE, c.radius * largest, c.half_height * largest);
            shape.offset = stretch(c.offset);
            if !positive(&[shape.radius, shape.half_height]) {
                return Err(bad("a capsule needs a radius and a height above 0", "set CapsuleShape"));
            }
        }
        Geometry::Hull(h) => {
            points = stores.list(h.points).unwrap_or_default().iter().map(|p| stretch(*p)).collect();
            shape.kind = ffi::HULL;
            if points.len() < 4 {
                return Err(bad("a hull needs at least 4 points", "set HullShape.points"));
            }
        }
        Geometry::Mesh(m) => {
            points = stores.list(m.points).unwrap_or_default().iter().map(|p| stretch(*p)).collect();
            indices = stores.list(m.triangles).unwrap_or_default().to_vec();
            shape.kind = ffi::MESH;
            let fits = indices.iter().all(|&i| (i as usize) < points.len());
            if indices.is_empty() || indices.len() % 3 != 0 || !fits {
                return Err(bad(
                    "a mesh needs triangles of three indices into its points",
                    "set MeshShape.points and MeshShape.triangles",
                ));
            }
        }
        Geometry::HeightField(h) => {
            heights = stores.list(h.heights).unwrap_or_default().iter().map(|y| y * scale[1]).collect();
            (shape.kind, shape.columns, shape.rows) = (ffi::HEIGHT_FIELD, h.columns, h.rows);
            shape.spacing = h.spacing;
            let count = u64::from(h.columns) * u64::from(h.rows);
            if h.columns < 2 || h.rows < 2 || heights.len() as u64 != count || !positive(&[h.spacing]) {
                return Err(bad("a height field needs columns * rows heights", "set HeightFieldShape"));
            }
        }
    }
    if points.iter().flatten().chain(&heights).any(|x| !x.is_finite()) {
        return Err(bad("a point is not a number", "fix the shape's points"));
    }
    shape.points = points.as_ptr().cast();
    shape.point_count = points.len() as u32;
    shape.indices = indices.as_ptr();
    shape.index_count = indices.len() as u32;
    shape.heights = heights.as_ptr();
    Ok((shape, (points, indices, heights)))
}

/// Calls `make` with what PhysX needs to make the body.
fn with_body<T>(
    world: &World,
    origin: Origin,
    w: &Wanted,
    make: impl FnOnce(&ffi::Body, &ffi::Shape, &[ffi::Part]) -> Result<T>,
) -> Result<T> {
    let (shape, _lists) = shape_of(world, w.id, w.make.geometry, w.make.scale)?;
    let mut parts = Vec::with_capacity(w.parts.len());
    let mut part_lists = Vec::with_capacity(w.parts.len());
    for part in &w.parts {
        let (shape, lists) = shape_of(world, part.id, part.geometry, part.scale)?;
        let finite = part.position.iter().chain(&part.rotation).all(|x| x.is_finite());
        if !finite {
            let message = "its place on its body is not a number".into();
            return Err(wrong("physics.not_finite", part.id, message, "set its Transform to real numbers"));
        }
        part_lists.push(lists);
        parts.push(ffi::Part {
            shape,
            pose: ffi::Pose { position: part.position, rotation: part.rotation },
            friction: part.surface.friction.max(0.0),
            restitution: part.surface.restitution.clamp(0.0, 1.0),
            layer: part.layers.layer,
            ignores: part.layers.ignores,
        });
    }
    let rigid = w.make.body.unwrap_or_default();
    let motion = match w.make.body {
        None => ffi::STATIC,
        Some(b) if b.kinematic => ffi::KINEMATIC,
        Some(_) => ffi::DYNAMIC,
    };
    let mut flags = 0;
    flags |= if rigid.weightless { ffi::WEIGHTLESS } else { 0 };
    flags |= if rigid.always_awake { ffi::ALWAYS_AWAKE } else { 0 };
    flags |= if w.make.trigger { ffi::TRIGGER } else { 0 };
    let body = ffi::Body {
        key: w.id.get(),
        motion,
        flags,
        pose: local_pose(origin, w.held.position, w.held.rotation),
        linear: w.held.velocity.linear,
        angular: w.held.velocity.angular,
        mass: rigid.mass,
        density: rigid.density.max(0.001),
        linear_damping: rigid.linear_damping.max(0.0),
        angular_damping: rigid.angular_damping.max(0.0),
        friction: w.make.surface.friction.max(0.0),
        restitution: w.make.surface.restitution.clamp(0.0, 1.0),
        layer: w.make.layers.layer,
        ignores: w.make.layers.ignores,
        locks: lock_bits(w.make.locks),
        centre: w.make.mass.centre,
        inertia: w.make.mass.inertia,
    };
    make(&body, &shape, &parts)
}

fn cannot_make(area: &mut Area, id: StableId) -> Error {
    let said = area.scene.complaint().map_or_else(|| "no reason given".into(), |c| c.0);
    let message = format!("PhysX cannot make the shape: {said}");
    wrong("physics.bad_shape", id, message, "see that the points do not all lie in one plane")
}

/// Adds one body to the area's scene.
fn add(world: &World, area: &mut Area, w: &Wanted) -> Result<i32> {
    with_body(world, area.origin, w, |body, shape, parts| {
        area.scene.add_body(body, shape, parts).ok_or_else(|| cannot_make(area, w.id))
    })
}

/// Adds the pieces of one ragdoll, the root first. Returns their handles in the same order.
fn add_ragdoll(world: &World, area: &mut Area, pieces: &[&Wanted]) -> Result<Vec<i32>> {
    let root = pieces[0].id;
    let Some(ragdoll) = area.scene.begin_ragdoll() else {
        return Err(not_a_ragdoll(root, "PhysX cannot make a ragdoll", "free memory and start again"));
    };
    let mut handles: Vec<i32> = Vec::with_capacity(pieces.len());
    let mut made: BTreeMap<StableId, i32> = BTreeMap::new();
    for w in pieces {
        let hang = w.make.limb.and_then(|l| l.hangs);
        let joint = hang.map(|h| {
            let mut joint = frames(&h.joint, h.joint.anchor_second.map(|x| x as f32));
            if let Some(hinge) = h.hinge {
                (joint.kind, joint.lower, joint.upper) = (ffi::HINGE, hinge.lower, hinge.upper);
                (joint.motor_speed, joint.motor_force) = (hinge.motor_speed, hinge.motor_torque);
            } else if let Some(ball) = h.ball {
                (joint.kind, joint.upper) = (ffi::BALL, ball.cone);
            }
            (made[&h.joint.second], joint)
        });
        let handle = with_body(world, area.origin, w, |body, shape, parts| {
            let parent = joint.as_ref().map(|(p, j)| (*p, j));
            area.scene.add_link(ragdoll, body, shape, parts, parent).ok_or_else(|| cannot_make(area, w.id))
        });
        match handle {
            Ok(handle) => {
                made.insert(w.id, handle);
                handles.push(handle);
            }
            Err(error) => {
                // What was made so far goes again.
                area.scene.end_ragdoll(ragdoll);
                handles.iter().for_each(|&h| area.scene.remove_body(h));
                return Err(error);
            }
        }
    }
    area.scene.end_ragdoll(ragdoll);
    Ok(handles)
}

/// A joint's places and axes as PhysX takes them; PhysX's joints turn about their x axis.
fn frames(joint: &Joint, second_position: [f32; 3]) -> ffi::Joint {
    let axis = Vec3::from(joint.axis).normalize_or(Vec3::X);
    let frame = Quat::from_rotation_arc(Vec3::X, axis);
    let turn = frame.to_array();
    let other_turn = (Quat::from_array(joint.rest_turn).conjugate() * frame).to_array();
    ffi::Joint {
        key: 0,
        kind: ffi::FIXED,
        first: -1,
        second: -1,
        frame_first: ffi::Pose { position: joint.anchor_first, rotation: turn },
        frame_second: ffi::Pose { position: second_position, rotation: other_turn },
        lower: 0.0,
        upper: 0.0,
        motor_speed: 0.0,
        motor_force: 0.0,
        stiffness: 0.0,
        damping: 0.0,
        break_force: joint.break_force,
        break_torque: joint.break_torque,
        contact: u32::from(!joint.no_contact),
    }
}

/// Brings PhysX up to date with the World without stepping it.
pub(crate) fn sync(world: &mut World, cache: &mut Cache) -> Result<Places> {
    let places = sync_bodies(world, cache)?;
    // Here and not only in the step, so that queries see characters too.
    crate::character::sync(world, cache, &places)?;
    // Areas that are gone have nothing left in them.
    cache.areas.retain(|&key, _| key == StableId::default() || places.areas.iter().any(|a| a.0 == key));
    Ok(places)
}

/// Keeps [`Touching`] and leaves in the events only what has changed. PhysX says a touch anew
/// for every body it is given, and never says that one ended on a body it no longer has. What
/// has been taken out of the World says nothing more.
fn only_new(
    world: &mut World,
    cache: &mut Cache,
    contacts: &mut Vec<Contact>,
    triggers: &mut Vec<TriggerEvent>,
    parted: Vec<(StableId, StableId)>,
    moved: &[(StableId, Held)],
) {
    let fresh = std::mem::replace(&mut cache.fresh, false);
    let gone = std::mem::take(&mut cache.gone);
    let mut stirred = std::mem::take(&mut cache.stirred);
    // Sides that the World edited or made anew. What PhysX only moved is not among them.
    let changed: BTreeSet<StableId> = stirred.union(&gone).copied().collect();
    let Some(touching) = world.resource::<Remembered>() else { return };
    // What this step found, and what it saw end, by pair.
    let found: BTreeSet<Pair> = (contacts.iter().map(|c| (c.a, c.b, false)))
        .chain(triggers.iter().filter(|t| t.entered).map(|t| (t.trigger, t.other, true)))
        .collect();
    let ended: BTreeSet<Pair> = (parted.iter().map(|&(a, b)| (a, b, false)))
        .chain(triggers.iter().filter(|t| !t.entered).map(|t| (t.trigger, t.other, true)))
        .collect();
    // And those PhysX moved: a sleeper that woke is among them.
    stirred.extend(moved.iter().map(|m| m.0));
    let doubtful = doubtful(touching, fresh, &gone, &stirred, found.iter().chain(&ended));
    // Those not looked at stay as they are.
    let (mut remove, mut join, mut leave) = (BTreeSet::new(), Vec::new(), Vec::new());
    let mut rouse = Vec::new();
    for &key in &doubtful {
        let mut unseen = false;
        let (a, b, trigger) = key;
        if world.entity(a).is_none() || world.entity(b).is_none() {
            remove.insert(key);
        } else if !found.contains(&key) && !ended.contains(&key) {
            let asleep = |id| world.entity(id).and_then(|e| world.get::<Sleep>(e)).is_some_and(|s| s.asleep);
            let zone = || world.entity(a).is_some_and(|e| world.get::<Trigger>(e).is_some());
            if cache.holds(a) && cache.holds(b) && (asleep(a) || asleep(b)) && (!trigger || zone()) {
                // PhysX looks at a sleeper only once something wakes it.
                unseen = true;
                // A zone has nothing to wake a sleeper with when it changes around it.
                if trigger && (changed.contains(&a) || changed.contains(&b)) {
                    rouse.extend([a, b]);
                }
            } else {
                remove.insert(key);
                if trigger {
                    triggers.push(TriggerEvent { trigger: a, other: b, entered: false });
                }
            }
        }
        if unseen != touching.unseen.contains(&key) {
            if unseen { join.push(key) } else { leave.push(key) }
        }
    }
    remove.extend(ended.iter().filter(|k| !found.contains(k) && touching.pairs.contains(k)));
    // Found and ended in one step: something passed through, unless it was inside before.
    let add: Vec<Pair> = found.iter().filter(|k| !ended.contains(k) && !touching.pairs.contains(k)).copied().collect();
    contacts.retain(|c| !touching.pairs.contains(&(c.a, c.b, false)));
    triggers.retain(|t| !t.entered || !touching.pairs.contains(&(t.trigger, t.other, true)));
    let dropped: Vec<StableId> =
        gone.iter().filter(|id| touching.resting.contains_key(id) && !cache.holds(**id)).copied().collect();
    if add.is_empty() && remove.is_empty() && join.is_empty() && leave.is_empty() && dropped.is_empty() {
        rouse.into_iter().for_each(|id| wake(world, id));
        return;
    }
    // A sleeper that has lost what it touched wakes: PhysX does this itself only for what it
    // has seen touch.
    for &(a, b, trigger) in &remove {
        for (lost, other) in [(a, b), (b, a)] {
            if !trigger && (world.entity(lost).is_none() || !cache.holds(lost)) {
                wake(world, other);
            }
        }
    }
    rouse.into_iter().for_each(|id| wake(world, id));
    let touching = world.resource_mut::<Remembered>().expect("read above");
    for key in &remove {
        touching.pairs.remove(key);
    }
    touching.pairs.extend(add);
    for key in &leave {
        touching.unseen.remove(key);
    }
    touching.unseen.extend(join);
    for id in dropped {
        touching.resting.remove(&id);
    }
}

/// The pairs to look at again after a step. One that PhysX has not reported since a side was made
/// can change only if PhysX speaks of it now, or one of its bodies moved, was edited or is gone.
/// A settled scene has none of those, so it costs nothing to have been rebuilt.
fn doubtful<'a>(
    touching: &Remembered,
    fresh: bool,
    gone: &BTreeSet<StableId>,
    stirred: &BTreeSet<StableId>,
    said: impl Iterator<Item = &'a Pair>,
) -> BTreeSet<Pair> {
    // All of them are walked only when the scene is new, or something was taken out.
    if fresh {
        return touching.pairs.clone();
    }
    let mut doubtful: BTreeSet<Pair> = said.filter(|k| touching.unseen.contains(k)).copied().collect();
    if !stirred.is_empty() {
        let moved = |(a, b, _): &&Pair| stirred.contains(a) || stirred.contains(b);
        doubtful.extend(touching.unseen.iter().filter(moved).copied());
    }
    if !gone.is_empty() {
        let remade = |(a, b, _): &&Pair| gone.contains(a) || gone.contains(b);
        doubtful.extend(touching.pairs.iter().filter(remade).copied());
    }
    doubtful
}

fn wake(world: &mut World, id: StableId) {
    let Some(entity) = world.entity(id) else { return };
    if world.get::<Sleep>(entity).is_some_and(|s| s.asleep)
        && let Some(sleep) = world.get_mut::<Sleep>(entity)
    {
        *sleep = Sleep::default();
    }
}

/// The body that carries `id` as one of its shapes. It looks through them all, which only an
/// entity that is not a body itself asks for.
fn part_of(wanted: &[Wanted], id: StableId) -> Option<StableId> {
    wanted.iter().find(|w| w.parts.iter().any(|p| p.id == id)).map(|w| w.id)
}

/// What holds each body that has a joint, as one number. Read from the World, so that a scene
/// built anew comes to the same number.
fn joint_marks(world: &mut World) -> Result<BTreeMap<StableId, u64>> {
    let mut joints: Vec<(StableId, [StableId; 2], u64)> = Vec::new();
    // No field of a joint keeps anything in the side stores.
    let stores = Stores::default();
    // What a joint can bear does not change how it holds: a sleeping wall made stronger or
    // weaker stays asleep.
    let holding = |joint: &Joint| Joint { break_force: 0.0, break_torque: 0.0, ..*joint };
    world.query::<(StableId, &Joint)>()?.for_each_page(|(ids, found)| {
        for (id, joint) in ids.iter().zip(found) {
            let mut hasher = Hasher64::new();
            holding(joint).hash_fields(&stores, &mut hasher);
            joints.push((*id, [joint.first, joint.second], hasher.finish()));
        }
    });
    macro_rules! kind {
        ($($c:ty),*) => {
            $(world.query::<(StableId, &Joint, &$c)>()?.for_each_page(|(ids, found, kinds)| {
                for row in 0..ids.len() {
                    let mut hasher = Hasher64::new();
                    hasher.write_bytes(<$c as Component>::NAME.as_bytes());
                    kinds[row].hash_fields(&stores, &mut hasher);
                    joints.push((ids[row], [found[row].first, found[row].second], hasher.finish()));
                }
            });)*
        };
    }
    kind!(HingeJoint, SliderJoint, BallJoint, DistanceJoint, JointSpring);
    // By joint; its own fields first, then those of its kinds, the order they were gathered in.
    joints.sort_by_key(|j| j.0);
    let mut marks: BTreeMap<StableId, Hasher64> = BTreeMap::new();
    for (_, ends, mark) in joints {
        for end in ends.into_iter().filter(|end| !end.is_none()) {
            marks.entry(end).or_default().write_u64(mark);
        }
    }
    Ok(marks.into_iter().map(|(end, hasher)| (end, hasher.finish())).collect())
}

/// Keeps where each sleeper lies.
fn rest(world: &mut World, moved: &[(StableId, Held)], wanted: &[Wanted]) -> Result<()> {
    let Some(known) = world.resource::<Remembered>() else { return Ok(()) };
    let pose = |held: &Held| (held.position, held.rotation);
    let changed: Vec<(StableId, Held)> = (moved.iter())
        .filter(|(id, held)| known.resting.get(id).map(|r| r.0) != held.sleep.asleep.then(|| pose(held)))
        .copied()
        .collect();
    if changed.is_empty() {
        return Ok(());
    }
    let asleep = changed.iter().any(|(_, held)| held.sleep.asleep);
    let joints = if asleep { joint_marks(world)? } else { BTreeMap::new() };
    let shapes: Vec<Option<u64>> = (changed.iter())
        .map(|(id, held)| {
            let found = wanted.binary_search_by_key(id, |w| w.id).ok().filter(|_| held.sleep.asleep);
            found.map(|at| resting_mark(world, &wanted[at], &joints))
        })
        .collect();
    let known = world.resource_mut::<Remembered>().expect("read above");
    for ((id, held), shape) in changed.into_iter().zip(shapes) {
        match shape {
            Some(shape) => known.resting.insert(id, (pose(&held), shape)),
            None => known.resting.remove(&id),
        };
    }
    Ok(())
}

/// The locked directions as the shim takes them: moving along x, y, z, then turning about them.
fn lock_bits(locks: LockedAxes) -> u32 {
    let all = locks.position.iter().chain(&locks.rotation);
    all.enumerate().fold(0, |bits, (at, &held)| bits | (u32::from(held) << at))
}

/// What a body is shaped like, what it runs into and what holds it, as one number.
fn resting_mark(world: &World, w: &Wanted, joints: &BTreeMap<StableId, u64>) -> u64 {
    let stores = world.stores();
    let mut hasher = Hasher64::new();
    hasher.write_u64(joints.get(&w.id).copied().unwrap_or(0));
    hasher.write_u64(u64::from(lock_bits(w.make.locks)));
    let main = (w.make.geometry, w.make.scale, [0.0; 3], [0.0; 4], w.make.layers);
    let parts = w.parts.iter().map(|p| (p.geometry, p.scale, p.position, p.rotation, p.layers));
    for (geometry, scale, position, rotation, layers) in std::iter::once(main).chain(parts) {
        let mut put = |numbers: &[f32]| numbers.iter().for_each(|&x| hasher.write_f32(x));
        put(&scale);
        put(&position);
        put(&rotation);
        let kind = match geometry {
            Geometry::Box(b) => {
                put(&b.half);
                put(&b.offset);
                0
            }
            Geometry::Sphere(s) => {
                put(&[s.radius]);
                put(&s.offset);
                1
            }
            Geometry::Capsule(c) => {
                put(&[c.radius, c.half_height]);
                put(&c.offset);
                2
            }
            Geometry::Hull(h) => {
                put(stores.list(h.points).unwrap_or_default().as_flattened());
                3
            }
            Geometry::Mesh(m) => {
                put(stores.list(m.points).unwrap_or_default().as_flattened());
                stores.list(m.triangles).unwrap_or_default().iter().for_each(|&i| hasher.write_u64(u64::from(i)));
                4
            }
            Geometry::HeightField(h) => {
                put(&[h.spacing]);
                put(stores.list(h.heights).unwrap_or_default());
                hasher.write_u64(u64::from(h.columns));
                hasher.write_u64(u64::from(h.rows));
                5
            }
        };
        hasher.write_u64(kind);
        hasher.write_u64(u64::from(layers.layer));
        hasher.write_u64(u64::from(layers.ignores));
    }
    hasher.finish()
}

/// Wakes a sleeper that the World has moved, pushed, reshaped or rejoined since it fell asleep.
/// PhysX does part of that by itself for a body it has, but not all of it, and one made anew
/// would be added asleep and hang where it is put.
fn wake_the_disturbed(world: &mut World, wanted: &mut [Wanted]) -> Result<()> {
    let sleepers = wanted.iter().any(|w| w.held.sleep.asleep);
    let joints = if sleepers { joint_marks(world)? } else { BTreeMap::new() };
    let Some(known) = world.resource::<Remembered>() else { return Ok(()) };
    let mut new_sleepers = Vec::new();
    let mut disturbed = Vec::new();
    for (at, w) in wanted.iter().enumerate() {
        if !w.held.sleep.asleep {
            continue;
        }
        let pose = (w.held.position, w.held.rotation);
        let pushed = w.held.velocity.linear != [0.0; 3] || w.held.velocity.angular != [0.0; 3];
        let shape = resting_mark(world, w, &joints);
        match known.resting.get(&w.id) {
            Some(&(lay, was)) if lay != pose || was != shape || pushed => disturbed.push(at),
            Some(_) => {}
            None if pushed => disturbed.push(at),
            None => new_sleepers.push((w.id, (pose, shape))),
        }
    }
    for at in disturbed {
        wanted[at].held.sleep = Sleep::default();
        wake(world, wanted[at].id);
    }
    if !new_sleepers.is_empty() {
        world.resource_mut::<Remembered>().expect("read above").resting.extend(new_sleepers);
    }
    Ok(())
}

fn sync_bodies(world: &mut World, cache: &mut Cache) -> Result<Places> {
    // Forgotten now and remembered at the end: after an error the World is read as a whole.
    let seen = cache.seen.take();
    complete(world)?;
    let places = Places::read(world)?;

    // Areas follow what they are told to, before anything is placed in them.
    for (&key, area) in &mut cache.areas {
        let follow = places.follow.get(&key).copied().unwrap_or_default();
        let at = world.entity(follow).and_then(|e| world.get::<Transform>(e)).map(|t| t.position);
        let Some(at) = at else { continue };
        let origin = area.origin.position();
        let far = (at[0] - origin.x).abs().max((at[2] - origin.z).abs()).max((at[1] - origin.y).abs());
        if far > SHIFT_AT {
            let to = Origin::near(WorldPos::new(at[0], at[1], at[2]));
            let by = to.position().to_local(area.origin);
            area.scene.shift(by);
            area.origin = to;
        }
    }
    for area in cache.areas.values_mut() {
        if area.gravity != places.gravity {
            area.gravity = places.gravity;
            area.scene.set_gravity(places.gravity);
        }
    }

    // With areas of their own, bodies move between scenes, which only the whole copy does.
    if let Some(seen) = seen
        && places.areas.is_empty()
        && cache.areas.keys().all(|&key| key == StableId::default())
        && let Some(moved) = only_moved(world, cache, &seen)?
    {
        for (at, held) in moved {
            cache.wanted[at].held = held;
            follow_world(cache, cache.wanted[at].id, held);
        }
        cache.seen = Some(Seen { stamp: world.change_stamp(), ..seen });
        return Ok(places);
    }

    let (mut wanted, chain) = wanted(world)?;
    cache.chain = chain;
    wake_the_disturbed(world, &mut wanted)?;
    ragdolls(world, &mut wanted)?;
    // A ragdoll is in one area, that of its root.
    let area_of = |w: &Wanted| {
        let root = w.make.limb.and_then(|l| wanted.binary_search_by_key(&l.root, |w| w.id).ok());
        places.area_of(root.map_or(w.held.position, |at| wanted[at].held.position))
    };

    // What is gone, changed or moved to another area is taken out first.
    let gone: Vec<StableId> = {
        let mut next = wanted.iter().peekable();
        (cache.bodies.iter())
            .filter(|&(&id, &(area, handle))| {
                while next.peek().is_some_and(|w| w.id < id) {
                    next.next();
                }
                let tracked = cache.areas[&area].bodies[handle as usize].as_ref().expect("in step with `bodies`");
                next.peek()
                    .filter(|w| w.id == id)
                    .is_none_or(|w| w.make != tracked.make || w.parts != tracked.parts || area_of(w) != area)
            })
            .map(|(&id, _)| id)
            .collect()
    };
    let gone = whole_ragdolls(cache, &wanted, gone);
    // All their joints first: PhysX takes a whole ragdoll out at once.
    gone.iter().for_each(|&id| cache.remove_joints_of(id));
    gone.into_iter().for_each(|id| cache.remove_body(id));

    let mut fresh = Vec::new();
    for w in &wanted {
        if cache.bodies.contains_key(&w.id) {
            follow_world(cache, w.id, w.held);
            continue;
        }
        let key = area_of(w);
        let follow = places.follow.get(&key).copied().unwrap_or_default();
        let followed = world.entity(follow).and_then(|e| world.get::<Transform>(e)).map(|t| t.position);
        let area = cache.area(key, &places, world.shared_pool(), followed.unwrap_or(w.held.position))?;
        // A ragdoll's pieces are made together, when the first of them comes up.
        let (pieces, handles): (Vec<&Wanted>, Vec<i32>) = match w.make.limb {
            Some(limb) => {
                let pieces: Vec<&Wanted> = tree(&wanted, limb.root).into_iter().map(|at| &wanted[at]).collect();
                let handles = add_ragdoll(world, area, &pieces)?;
                (pieces, handles)
            }
            None => (vec![w], vec![add(world, area, w)?]),
        };
        for (w, &handle) in pieces.iter().zip(&handles) {
            if area.bodies.len() <= handle as usize {
                area.bodies.resize_with(handle as usize + 1, || None);
            }
            area.bodies[handle as usize] = Some(Tracked {
                id: w.id,
                handle,
                make: w.make,
                parts: w.parts.clone(),
                held: w.held,
                local_gravity: None,
            });
        }
        for (w, handle) in pieces.into_iter().zip(handles) {
            cache.bodies.insert(w.id, (key, handle));
            fresh.push((key, handle));
        }
    }

    joints(world, cache, &wanted)?;

    // Last, because making a joint wakes its bodies.
    for (key, handle) in fresh {
        let area = cache.areas.get_mut(&key).expect("just used");
        let tracked = area.bodies[handle as usize].as_ref().expect("just added");
        if tracked.make.body.is_some_and(|b| !b.kinematic) {
            let sleep = tracked.held.sleep;
            area.scene.set_sleep(handle, sleep.asleep, sleep.time_left, false);
        }
    }

    cache.wanted = wanted;
    cache.seen = Some(Seen { stamp: world.change_stamp(), counts: counts(world)? });
    Ok(places)
}

/// Adds to what is to be taken out every other piece of a ragdoll that changes: a ragdoll is
/// made and unmade as one.
fn whole_ragdolls(cache: &Cache, wanted: &[Wanted], gone: Vec<StableId>) -> Vec<StableId> {
    let root_before = |id: StableId| {
        let &(area, handle) = cache.bodies.get(&id)?;
        cache.areas[&area].bodies[handle as usize].as_ref()?.make.limb.map(|l| l.root)
    };
    let root_after = |id: StableId| {
        let at = wanted.binary_search_by_key(&id, |w| w.id).ok()?;
        wanted[at].make.limb.map(|l| l.root)
    };
    // Ragdolls that lose or change a piece, or gain one.
    let mut changing: BTreeSet<StableId> = BTreeSet::new();
    let arriving = wanted.iter().filter(|w| !cache.bodies.contains_key(&w.id)).map(|w| w.id);
    for id in gone.iter().copied().chain(arriving) {
        changing.extend(root_before(id).into_iter().chain(root_after(id)));
    }
    let mut gone: BTreeSet<StableId> = gone.into_iter().collect();
    loop {
        let more: Vec<StableId> = (cache.bodies.keys().copied())
            .filter(|id| !gone.contains(id))
            .filter(|&id| root_before(id).into_iter().chain(root_after(id)).any(|r| changing.contains(&r)))
            .collect();
        if more.is_empty() {
            return gone.into_iter().collect();
        }
        for id in more {
            changing.extend(root_before(id).into_iter().chain(root_after(id)));
            gone.insert(id);
        }
    }
}

/// Gravity that differs from the world's is applied body by body.
fn accelerate(cache: &mut Cache, places: &Places) {
    for area in cache.areas.values_mut() {
        for tracked in area.bodies.iter_mut().flatten() {
            let Some(body) = tracked.make.body.filter(|b| !b.kinematic) else { continue };
            let here = places.gravity_at(tracked.held.position);
            let local = (here != places.gravity && !body.weightless).then_some(here);
            if local.is_some() != tracked.local_gravity.is_some() {
                area.scene.set_weightless(tracked.handle, local.is_some() || body.weightless);
            }
            tracked.local_gravity = local;
            if let Some(acceleration) = local {
                area.scene.accelerate(tracked.handle, acceleration);
            }
        }
    }
}

/// Hands each [`Impulse`] to PhysX, in ID order, and clears it.
fn impulses(world: &mut World, cache: &mut Cache) -> Result<()> {
    let mut all: Vec<(StableId, Impulse)> = Vec::new();
    world.query::<(StableId, &Impulse)>()?.for_each_page(|(ids, impulses)| {
        let set = ids.iter().zip(impulses).filter(|(_, i)| **i != Impulse::default());
        all.extend(set.map(|(&id, &i)| (id, i)));
    });
    all.sort_by_key(|i| i.0);
    for (id, impulse) in all {
        if !impulse.linear.iter().chain(&impulse.angular).all(|x| x.is_finite()) {
            let message = "its impulse is not a number".into();
            return Err(wrong("physics.not_finite", id, message, "set Impulse to real numbers"));
        }
        if let Some((area, handle)) = cache.tracked(id) {
            area.scene.impulse(handle, impulse.linear, impulse.angular);
        } else if let Some(body) = part_of(&cache.wanted, id) {
            let message = format!("it is a part of {body}, so it cannot be pushed on its own");
            return Err(wrong("physics.on_a_part", id, message, "put the Impulse on the body"));
        }
        if let Some(entity) = world.entity(id)
            && let Some(done) = world.get_mut::<Impulse>(entity)
        {
            *done = Impulse::default();
        }
    }
    Ok(())
}

fn joints(world: &mut World, cache: &mut Cache, wanted: &[Wanted]) -> Result<()> {
    let mut all: Vec<(StableId, JointMake)> = Vec::new();
    world
        .query_filtered::<(StableId, &Joint, Option<&HingeJoint>, Option<&SliderJoint>, Option<&BallJoint>, Option<&DistanceJoint>), Without<Ragdoll>>()?
        .for_each_page(|(ids, joints, hinges, sliders, balls, distances)| {
            for row in 0..ids.len() {
                let make = JointMake {
                    joint: joints[row],
                    hinge: hinges.as_ref().map(|x| x[row]),
                    slider: sliders.as_ref().map(|x| x[row]),
                    ball: balls.as_ref().map(|x| x[row]),
                    distance: distances.as_ref().map(|x| x[row]),
                    spring: None,
                };
                all.push((ids[row], make));
            }
        });
    all.sort_by_key(|j| j.0);
    world.query::<(StableId, &JointSpring)>()?.for_each_page(|(ids, springs)| {
        for (id, spring) in ids.iter().zip(springs) {
            if let Ok(found) = all.binary_search_by_key(id, |j| j.0) {
                all[found].1.spring = Some(*spring);
            }
        }
    });
    let present: BTreeSet<StableId> = all.iter().map(|j| j.0).collect();
    let dropped: Vec<StableId> = cache.joints.keys().filter(|id| !present.contains(id)).copied().collect();
    dropped.into_iter().for_each(|id| cache.remove_joint(id));

    for (id, make) in all {
        if cache.joints.get(&id).is_some_and(|t| t.make == make) {
            continue;
        }
        cache.remove_joint(id);
        let joint = make.joint;
        if joint.broken {
            continue;
        }
        let kinds = [make.hinge.is_some(), make.slider.is_some(), make.ball.is_some(), make.distance.is_some()];
        if kinds.iter().filter(|k| **k).count() > 1 {
            let message = "it is a joint of two kinds".into();
            return Err(wrong("physics.two_joints", id, message, "keep one of the joint components"));
        }
        if make.spring.is_some() && make.distance.is_none() {
            let message = "a spring works on a distance joint".into();
            return Err(wrong("physics.bad_joint", id, message, "add DistanceJoint, or remove JointSpring"));
        }
        if joint.first.is_none() || joint.first == joint.second {
            let message = "a joint needs a first body, and another one or none".into();
            return Err(wrong("physics.bad_joint", id, message, "set Joint.first and Joint.second"));
        }
        // A body that no longer exists takes its joints with it; one without a shape is a mistake.
        let body = |end: StableId| -> Result<Option<(StableId, i32)>> {
            match cache.bodies.get(&end) {
                Some(&at) => Ok(Some(at)),
                None if world.entity(end).is_none() => Ok(None),
                None => Err(match part_of(wanted, end) {
                    Some(body) => {
                        let message = format!("the joint holds {end}, which is a part of {body}");
                        wrong("physics.on_a_part", id, message, "join the body instead of its part")
                    }
                    None => {
                        let message = format!("the joint holds {end}, which has no shape");
                        wrong("physics.bad_joint", id, message, "join entities that have a shape")
                    }
                }),
            }
        };
        let Some((area, first)) = body(joint.first)? else { continue };
        let second = if joint.second.is_none() {
            -1
        } else {
            let Some((other, second)) = body(joint.second)? else { continue };
            if other != area {
                let message = "the joint holds bodies of two physics areas".into();
                return Err(wrong("physics.across_areas", id, message, "keep joined bodies in one area"));
            }
            second
        };
        let moves = |handle: i32| {
            cache.areas[&area].bodies[handle as usize]
                .as_ref()
                .is_some_and(|t| t.make.body.is_some_and(|b| !b.kinematic))
        };
        if !moves(first) && (second < 0 || !moves(second)) {
            // Welds between held pieces wait until one of them is let go.
            let held = |handle: i32| {
                cache.areas[&area].bodies[handle as usize]
                    .as_ref()
                    .is_some_and(|t| t.make.body.is_some_and(|b| b.kinematic))
            };
            if held(first) || (second >= 0 && held(second)) {
                continue;
            }
            let message = "a joint needs at least one moving body".into();
            return Err(wrong("physics.bad_joint", id, message, "give one of its bodies a RigidBody"));
        }
        let scene = cache.areas.get_mut(&area).expect("a tracked body's area exists");
        let at_second = WorldPos::new(joint.anchor_second[0], joint.anchor_second[1], joint.anchor_second[2]);
        let second_position =
            if second < 0 { at_second.to_local(scene.origin) } else { joint.anchor_second.map(|x| x as f32) };
        let mut out = frames(&joint, second_position);
        (out.key, out.first, out.second) = (id.get(), first, second);
        if let Some(h) = make.hinge {
            (out.kind, out.lower, out.upper) = (ffi::HINGE, h.lower, h.upper);
            (out.motor_speed, out.motor_force) = (h.motor_speed, h.motor_torque);
        } else if let Some(s) = make.slider {
            (out.kind, out.lower, out.upper) = (ffi::SLIDER, s.lower, s.upper);
            (out.motor_speed, out.motor_force) = (s.motor_speed, s.motor_force);
        } else if let Some(b) = make.ball {
            (out.kind, out.upper) = (ffi::BALL, b.cone);
        } else if let Some(d) = make.distance {
            (out.kind, out.lower, out.upper) = (ffi::DISTANCE, d.min.max(0.0), d.max.max(0.0));
            if let Some(spring) = make.spring {
                (out.stiffness, out.damping) = (spring.stiffness.max(0.0), spring.damping.max(0.0));
            }
        }
        let handle = scene.scene.add_joint(&out).ok_or_else(|| {
            let said = scene.scene.complaint().map_or_else(|| "no reason given".into(), |c| c.0);
            wrong("physics.bad_joint", id, format!("PhysX cannot make the joint: {said}"), "check its anchors")
        })?;
        cache.joints.insert(id, TrackedJoint { handle, area, make });
    }
    Ok(())
}

/// Steps every area once and writes what moved back into the World.
pub(crate) fn step(world: &mut World, cache: &mut Cache, drivers: &[crate::Driver], seconds: f32) -> Result<()> {
    let places = sync(world, cache)?;
    accelerate(cache, &places);
    impulses(world, cache)?;
    let mut driving = crate::Driving::new(cache, seconds);
    for driver in drivers {
        driver(world, &mut driving)?;
    }
    crate::character::step(world, cache, &places, seconds)?;
    let mut moved: Vec<(StableId, Held)> = Vec::new();
    let (mut contacts, mut triggers, mut breaks) = (Vec::new(), Vec::new(), Vec::new());
    let mut parted: Vec<(StableId, StableId)> = Vec::new();
    for area in cache.areas.values_mut() {
        area.scene.step(seconds);
        let origin = area.origin;
        for state in area.scene.states() {
            let Some(tracked) = &mut area.bodies[state.handle as usize] else { continue };
            tracked.held = Held {
                position: world_position(origin, state.pose.position),
                rotation: state.pose.rotation,
                velocity: Velocity { linear: state.linear, angular: state.angular },
                sleep: Sleep { asleep: state.asleep != 0, time_left: state.time_left },
            };
            moved.push((tracked.id, tracked.held));
        }
        contacts.extend(area.scene.contacts().iter().map(|c| Contact {
            a: StableId::new(c.a),
            b: StableId::new(c.b),
            position: {
                let at = world_position(origin, c.position);
                WorldPos::new(at[0], at[1], at[2])
            },
            normal: c.normal,
            impulse: c.impulse,
        }));
        triggers.extend(area.scene.triggers().iter().map(|t| TriggerEvent {
            trigger: StableId::new(t.trigger),
            other: StableId::new(t.other),
            entered: t.entered != 0,
        }));
        breaks.extend(area.scene.breaks().iter().map(|&k| StableId::new(k)));
        parted.extend(area.scene.parted().iter().map(|p| (StableId::new(p.a), StableId::new(p.b))));
        if let Some((said, about)) = area.scene.complaint() {
            let error = Error::new("physics.physx_error", said, "see the entities changed in the last ticks");
            return Err(match about {
                Some(id) => error.with_entity(StableId::new(id)),
                None => error,
            });
        }
    }

    moved.sort_by_key(|m| m.0);
    // Asked before writing: whether the World still is as the copy above found it.
    let untouched = match &cache.seen {
        Some(seen) => only_moved(world, cache, seen)?.is_some_and(|changed| changed.is_empty()),
        None => false,
    };
    world.query_filtered::<(StableId, &mut Transform, &mut Velocity, &mut Sleep), With<RigidBody>>()?.for_each_page(
        |(ids, mut at, mut velocity, mut sleep)| {
            for row in 0..ids.len() {
                let Ok(found) = moved.binary_search_by_key(&ids[row], |m| m.0) else { continue };
                let held = moved[found].1;
                at[row].position = held.position;
                at[row].rotation = held.rotation;
                velocity[row] = held.velocity;
                sleep[row] = held.sleep;
            }
        },
    );

    // What was just written is what the World holds now; the next copy compares with that, so
    // that a command putting a body back where it was before the step is seen. Both are in ID
    // order.
    let mut next = moved.iter().peekable();
    for entry in &mut cache.wanted {
        while next.peek().is_some_and(|m| m.0 < entry.id) {
            next.next();
        }
        if let Some(m) = next.peek().filter(|m| m.0 == entry.id) {
            entry.held = m.1;
        }
    }
    // If nothing else changed, the next copy need not read what was just written.
    if untouched && let Some(seen) = &mut cache.seen {
        seen.stamp = world.change_stamp();
    }

    breaks.sort_unstable();
    for &joint in &breaks {
        if let Some(entity) = world.entity(joint)
            && let Some(broken) = world.get_mut::<Joint>(entity)
        {
            broken.broken = true;
        }
        cache.remove_joint(joint);
    }
    rest(world, &moved, &cache.wanted)?;
    only_new(world, cache, &mut contacts, &mut triggers, parted, &moved);
    contacts.sort_by_key(|c| (c.a, c.b));
    triggers.sort_by_key(|t| (t.trigger, t.other, t.entered));
    send(world, contacts);
    send(world, triggers);
    send(world, breaks.into_iter().map(|joint| JointBroke { joint }).collect());
    crate::probe::answer(world, cache)
}

fn send<E: Clone + Send + Sync + 'static>(world: &mut World, events: Vec<E>) {
    if let Some(queue) = world.resource_mut::<Events<E>>() {
        events.into_iter().for_each(|e| queue.send(e));
    }
}

/// Every component physics reads or writes.
pub(crate) fn register_components(world: &mut World) -> Result<()> {
    fn add<C: Component>(world: &mut World) -> Result<()> {
        world.register::<C>().map(drop)
    }
    valkyrie_scene::register(world)?;
    add::<RigidBody>(world)?;
    add::<Velocity>(world)?;
    add::<Sleep>(world)?;
    add::<Impulse>(world)?;
    add::<MassProperties>(world)?;
    add::<Character>(world)?;
    add::<CharacterControl>(world)?;
    add::<CharacterMotion>(world)?;
    add::<CharacterState>(world)?;
    add::<Ragdoll>(world)?;
    add::<crate::RayProbe>(world)?;
    add::<BoxShape>(world)?;
    add::<SphereShape>(world)?;
    add::<CapsuleShape>(world)?;
    add::<HullShape>(world)?;
    add::<MeshShape>(world)?;
    add::<HeightFieldShape>(world)?;
    add::<Surface>(world)?;
    add::<CollisionLayers>(world)?;
    add::<Trigger>(world)?;
    add::<GravityArea>(world)?;
    add::<PhysicsArea>(world)?;
    add::<Joint>(world)?;
    add::<HingeJoint>(world)?;
    add::<SliderJoint>(world)?;
    add::<BallJoint>(world)?;
    add::<DistanceJoint>(world)?;
    add::<JointSpring>(world)?;
    add::<LockedAxes>(world)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(a: u64, b: u64) -> Pair {
        (StableId::new(a), StableId::new(b), false)
    }

    fn ids(of: &[u64]) -> BTreeSet<StableId> {
        of.iter().map(|&n| StableId::new(n)).collect()
    }

    /// Two thousand sleeping pairs that PhysX has not seen since the scene was rebuilt.
    fn asleep() -> Remembered {
        let pairs: BTreeSet<Pair> = (0..2000).map(|n| pair(1, 10 + n)).chain([pair(3000, 3001)]).collect();
        Remembered { unseen: pairs.clone(), pairs, resting: Default::default() }
    }

    fn chosen(fresh: bool, gone: &[u64], stirred: &[u64], said: &[Pair]) -> Vec<Pair> {
        doubtful(&asleep(), fresh, &ids(gone), &ids(stirred), said.iter()).into_iter().collect()
    }

    #[test]
    fn a_scene_where_nothing_happens_has_no_pair_to_look_at() {
        assert_eq!(chosen(false, &[], &[], &[]), []);
        // A pair PhysX speaks of that is new, or that it knows well, is not looked up here.
        assert_eq!(chosen(false, &[], &[], &[pair(7000, 7001)]), []);
    }

    #[test]
    fn only_the_pairs_something_happened_to_are_looked_at() {
        assert_eq!(chosen(false, &[], &[3001], &[]), [pair(3000, 3001)]);
        assert_eq!(chosen(false, &[], &[12], &[]), [pair(1, 12)]);
        assert_eq!(chosen(false, &[], &[], &[pair(1, 12)]), [pair(1, 12)]);
        assert_eq!(chosen(false, &[3000], &[], &[]), [pair(3000, 3001)]);
        assert_eq!(chosen(true, &[], &[], &[]).len(), 2001);
    }
}
