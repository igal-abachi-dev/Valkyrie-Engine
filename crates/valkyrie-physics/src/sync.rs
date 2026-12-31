//! The World owns the state; PhysX holds a copy. Each step: what changed in the World goes to
//! PhysX, PhysX steps, and what moved comes back.
//!
//! Everything is created in `StableId` order, so that a scene built again from the same World
//! is the same scene.

use crate::components::*;
use crate::events::{Contact, JointBroke, TriggerEvent};
use crate::ffi;
use crate::joints::{BallJoint, DistanceJoint, HingeJoint, Joint, SliderJoint};
use crate::scene::Scene;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use valkyrie_core::{Error, Origin, Quat, Result, StableId, ThreadPool, Vec3, WorldPos};
use valkyrie_ecs::{Component, Events, With, Without, World};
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
    surface: Surface,
    layers: CollisionLayers,
    trigger: bool,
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
}

pub(crate) struct Tracked {
    id: StableId,
    handle: i32,
    make: Make,
    held: Held,
    /// Set while a gravity area other than the world's acts on it.
    local_gravity: Option<[f32; 3]>,
}

#[derive(Clone, Copy, PartialEq)]
struct JointMake {
    joint: Joint,
    hinge: Option<HingeJoint>,
    slider: Option<SliderJoint>,
    ball: Option<BallJoint>,
    distance: Option<DistanceJoint>,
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
}

impl Cache {
    pub fn new() -> Self {
        Cache {
            areas: BTreeMap::new(),
            bodies: BTreeMap::new(),
            joints: BTreeMap::new(),
            characters: Default::default(),
        }
    }

    fn remove_joint(&mut self, id: StableId) {
        if let Some(joint) = self.joints.remove(&id)
            && let Some(area) = self.areas.get_mut(&joint.area)
        {
            area.scene.remove_joint(joint.handle);
        }
    }

    fn remove_body(&mut self, id: StableId) {
        // Its joints go first: PhysX must not hold a joint to a body that is gone.
        let joined: Vec<StableId> = (self.joints.iter())
            .filter(|(_, j)| j.make.joint.first == id || j.make.joint.second == id)
            .map(|(&j, _)| j)
            .collect();
        joined.into_iter().for_each(|j| self.remove_joint(j));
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
        if !self.areas.contains_key(&key) {
            let area = Area {
                scene: Scene::new(places.gravity, pool)?,
                origin: Origin::near(WorldPos::new(near[0], near[1], near[2])),
                gravity: places.gravity,
                bodies: Vec::new(),
            };
            self.areas.insert(key, area);
        }
        Ok(self.areas.get_mut(&key).expect("inserted above"))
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
                        make: Make {
                            geometry: Geometry::$variant(shapes[row]),
                            scale,
                            body: bodies.as_ref().map(|b| b[row]),
                            mass: MassProperties::default(),
                            surface: surfaces.as_ref().map_or_else(Surface::default, |s| s[row]),
                            layers: layers.as_ref().map_or_else(CollisionLayers::default, |l| l[row]),
                            trigger: triggers.is_some(),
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

/// Every entity with a shape, in ID order.
fn wanted(world: &mut World) -> Result<Vec<Wanted>> {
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
    for w in &wanted {
        let moves = w.make.body.is_some_and(|b| !b.kinematic);
        if moves && parented.contains_key(&w.id) {
            let message = "a moving body hangs on a parent".into();
            return Err(wrong("physics.parented_body", w.id, message, "remove its Parent, or make it kinematic"));
        }
        if w.make.body.is_some() && matches!(w.make.geometry, Geometry::Mesh(_) | Geometry::HeightField(_)) {
            let message = "a mesh or a height field can only be part of the fixed world".into();
            return Err(wrong("physics.mesh_moves", w.id, message, "remove its RigidBody, or use a box or a hull"));
        }
        let finite = w.held.position.iter().all(|x| x.is_finite())
            && w.held
                .rotation
                .iter()
                .chain(&w.held.velocity.linear)
                .chain(&w.held.velocity.angular)
                .all(|x| x.is_finite());
        if !finite {
            let message = "its place or speed is not a number".into();
            return Err(wrong("physics.not_finite", w.id, message, "set its Transform and Velocity to real numbers"));
        }
    }
    Ok(wanted)
}

fn local_pose(origin: Origin, position: [f64; 3], rotation: [f32; 4]) -> ffi::Pose {
    let position = WorldPos::new(position[0], position[1], position[2]).to_local(origin);
    ffi::Pose { position, rotation }
}

pub(crate) fn world_position(origin: Origin, local: [f32; 3]) -> [f64; 3] {
    let at = WorldPos::from_local(origin, local);
    [at.x, at.y, at.z]
}

/// Adds one body to the area's scene.
fn add(world: &World, area: &mut Area, w: &Wanted) -> Result<i32> {
    let scale = w.make.scale.map(f32::abs);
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
    let bad = |message: &str, fix: &str| wrong("physics.bad_shape", w.id, message.into(), fix);
    let positive = |v: &[f32]| v.iter().all(|x| x.is_finite() && *x > 0.0);
    // Kept until the shim has copied them.
    let (mut points, mut indices, mut heights) = (Vec::<[f32; 3]>::new(), Vec::<u32>::new(), Vec::<f32>::new());
    let stores = world.stores();
    match w.make.geometry {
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
        pose: local_pose(area.origin, w.held.position, w.held.rotation),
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
        centre: w.make.mass.centre,
        inertia: w.make.mass.inertia,
    };
    area.scene.add_body(&body, &shape).ok_or_else(|| {
        let said = area.scene.complaint().unwrap_or_else(|| "no reason given".into());
        bad(&format!("PhysX cannot make the shape: {said}"), "see that the points do not all lie in one plane")
    })
}

/// Brings PhysX up to date with the World without stepping it.
pub(crate) fn sync(world: &mut World, cache: &mut Cache) -> Result<Places> {
    complete(world)?;
    let places = Places::read(world)?;
    let wanted = wanted(world)?;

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
                    .is_none_or(|w| w.make != tracked.make || places.area_of(w.held.position) != area)
            })
            .map(|(&id, _)| id)
            .collect()
    };
    gone.into_iter().for_each(|id| cache.remove_body(id));

    for area in cache.areas.values_mut() {
        if area.gravity != places.gravity {
            area.gravity = places.gravity;
            area.scene.set_gravity(places.gravity);
        }
    }

    let mut fresh = Vec::new();
    for w in &wanted {
        if let Some(&(key, handle)) = cache.bodies.get(&w.id) {
            let area = cache.areas.get_mut(&key).expect("a tracked body's area exists");
            let tracked = area.bodies[handle as usize].as_mut().expect("in step with `bodies`");
            let was = tracked.held;
            if was == w.held {
                continue;
            }
            tracked.held = w.held;
            let kinematic = w.make.body.is_some_and(|b| b.kinematic);
            let origin = area.origin;
            if was.position != w.held.position || was.rotation != w.held.rotation {
                let pose = local_pose(origin, w.held.position, w.held.rotation);
                if kinematic {
                    area.scene.set_target(handle, &pose);
                } else {
                    area.scene.set_pose(handle, &pose);
                }
            }
            if was.velocity != w.held.velocity {
                area.scene.set_velocity(handle, w.held.velocity.linear, w.held.velocity.angular);
            }
            if was.sleep != w.held.sleep {
                area.scene.set_sleep(handle, w.held.sleep.asleep, w.held.sleep.time_left, false);
            }
            continue;
        }
        let key = places.area_of(w.held.position);
        let follow = places.follow.get(&key).copied().unwrap_or_default();
        let followed = world.entity(follow).and_then(|e| world.get::<Transform>(e)).map(|t| t.position);
        let area = cache.area(key, &places, world.shared_pool(), followed.unwrap_or(w.held.position))?;
        let handle = add(world, area, w)?;
        if area.bodies.len() <= handle as usize {
            area.bodies.resize_with(handle as usize + 1, || None);
        }
        area.bodies[handle as usize] =
            Some(Tracked { id: w.id, handle, make: w.make, held: w.held, local_gravity: None });
        cache.bodies.insert(w.id, (key, handle));
        fresh.push((key, handle));
    }

    joints(world, cache)?;

    // Last, because making a joint wakes its bodies.
    for (key, handle) in fresh {
        let area = cache.areas.get_mut(&key).expect("just used");
        let tracked = area.bodies[handle as usize].as_ref().expect("just added");
        if tracked.make.body.is_some_and(|b| !b.kinematic) {
            let sleep = tracked.held.sleep;
            area.scene.set_sleep(handle, sleep.asleep, sleep.time_left, false);
        }
    }

    Ok(places)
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
        }
        if let Some(entity) = world.entity(id)
            && let Some(done) = world.get_mut::<Impulse>(entity)
        {
            *done = Impulse::default();
        }
    }
    Ok(())
}

fn joints(world: &mut World, cache: &mut Cache) -> Result<()> {
    let mut all: Vec<(StableId, JointMake)> = Vec::new();
    world
        .query::<(StableId, &Joint, Option<&HingeJoint>, Option<&SliderJoint>, Option<&BallJoint>, Option<&DistanceJoint>)>()?
        .for_each_page(|(ids, joints, hinges, sliders, balls, distances)| {
            for row in 0..ids.len() {
                let make = JointMake {
                    joint: joints[row],
                    hinge: hinges.as_ref().map(|x| x[row]),
                    slider: sliders.as_ref().map(|x| x[row]),
                    ball: balls.as_ref().map(|x| x[row]),
                    distance: distances.as_ref().map(|x| x[row]),
                };
                all.push((ids[row], make));
            }
        });
    all.sort_by_key(|j| j.0);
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
        if joint.first.is_none() || joint.first == joint.second {
            let message = "a joint needs a first body, and another one or none".into();
            return Err(wrong("physics.bad_joint", id, message, "set Joint.first and Joint.second"));
        }
        // A body that no longer exists takes its joints with it; one without a shape is a mistake.
        let body = |end: StableId| -> Result<Option<(StableId, i32)>> {
            match cache.bodies.get(&end) {
                Some(&at) => Ok(Some(at)),
                None if world.entity(end).is_none() => Ok(None),
                None => {
                    let message = format!("the joint holds {end}, which has no shape");
                    Err(wrong("physics.bad_joint", id, message, "join entities that have a shape"))
                }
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
            let message = "a joint needs at least one moving body".into();
            return Err(wrong("physics.bad_joint", id, message, "give one of its bodies a RigidBody"));
        }
        let scene = cache.areas.get_mut(&area).expect("a tracked body's area exists");
        // PhysX's joints turn about their x axis.
        let axis = Vec3::from(joint.axis).normalize_or(Vec3::X);
        let frame = Quat::from_rotation_arc(Vec3::X, axis);
        let turn = frame.to_array();
        let other_turn = (Quat::from_array(joint.rest_turn).conjugate() * frame).to_array();
        let at_second = WorldPos::new(joint.anchor_second[0], joint.anchor_second[1], joint.anchor_second[2]);
        let second_position =
            if second < 0 { at_second.to_local(scene.origin) } else { joint.anchor_second.map(|x| x as f32) };
        let mut out = ffi::Joint {
            key: id.get(),
            kind: ffi::FIXED,
            first,
            second,
            frame_first: ffi::Pose { position: joint.anchor_first, rotation: turn },
            frame_second: ffi::Pose { position: second_position, rotation: other_turn },
            lower: 0.0,
            upper: 0.0,
            motor_speed: 0.0,
            motor_force: 0.0,
            break_force: joint.break_force,
            break_torque: joint.break_torque,
            contact: u32::from(!joint.no_contact),
        };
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
        }
        let handle = scene.scene.add_joint(&out).ok_or_else(|| {
            let said = scene.scene.complaint().unwrap_or_else(|| "no reason given".into());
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
        if let Some(said) = area.scene.complaint() {
            return Err(Error::new("physics.physx_error", said, "see the entities changed in the last ticks"));
        }
    }

    moved.sort_by_key(|m| m.0);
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

    breaks.sort_unstable();
    for &joint in &breaks {
        if let Some(entity) = world.entity(joint)
            && let Some(broken) = world.get_mut::<Joint>(entity)
        {
            broken.broken = true;
        }
        cache.remove_joint(joint);
    }
    contacts.sort_by_key(|c| (c.a, c.b));
    triggers.sort_by_key(|t| (t.trigger, t.other, t.entered));
    send(world, contacts);
    send(world, triggers);
    send(world, breaks.into_iter().map(|joint| JointBroke { joint }).collect());
    Ok(())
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
    Ok(())
}
