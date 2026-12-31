//! Camera rigs: following, over the shoulder, first person, chasing, two fighters from the side,
//! and fixed or moving shots. A game that wants them calls [`register`] and [`add_systems`]; they
//! move every entity with a [`FollowCamera`] or a [`CameraShot`] and a `Transform` after the
//! physics step, and turn it so that its north (-z) faces what it shows, as a
//! [`Viewpoint`] looks. Such an entity has no parent; what it follows or looks at may have one.
//! From above is a [`FollowCamera`] with a `pitch` near its limit and a long `distance`.
//!
//! A rig that cannot be worked out is an error, `physics.bad_camera`: a camera with a parent,
//! one that names itself, or a number that is not one.

use crate::Physics;
use crate::query::{Probe, Ray};
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use valkyrie_core::{Error, Hasher64, Quat, Result, StableId, Vec3, WorldPos};
use valkyrie_ecs::{Component, Schedule, World};
use valkyrie_engine::{InStage, Stage, Viewpoint};
use valkyrie_scene::{GlobalTransform, Parent, Transform, compose};

/// Follows `target`. `yaw` and `pitch` are the game's to set, from a mouse or a stick, unless
/// `turn_with` or `second` sets the `yaw`. If the entity has a [`Viewpoint`], the rig sets how
/// wide it sees, for a picture of 16 by 9.
///
/// ```
/// use valkyrie_physics::camera::FollowCamera;
///
/// assert!(!FollowCamera::default().first_person);
/// ```
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct FollowCamera {
    /// What is followed.
    pub target: StableId,
    /// Which way it looks, turned left from +z.
    #[field(units = "rad")]
    pub yaw: f32,
    /// How far down it looks; negative looks up.
    #[field(units = "rad", min = -1.55, max = 1.55)]
    pub pitch: f32,
    /// How far behind the point it looks at.
    #[field(units = "m", min = 0.0)]
    pub distance: f32,
    /// How far above the target's position that point is.
    #[field(units = "m")]
    pub height: f32,
    /// The room it keeps from walls.
    #[field(units = "m", min = 0.01)]
    pub radius: f32,
    /// How fast it moves out again once a wall is past. Moving in is at once.
    #[field(units = "m/s", min = 0.0)]
    pub ease_out: f32,
    /// How fast the point looked at catches up with the target; 0 keeps them together.
    #[field(units = "1/s", min = 0.0)]
    pub follow: f32,
    /// From the point looked at, not from behind it.
    pub first_person: bool,
    /// The angle of view from top to bottom when still.
    #[field(units = "rad", min = 0.1, max = 2.8)]
    pub field_of_view: f32,
    /// How much wider the view gets for each m/s of speed, up to 0.35 rad more.
    #[field(units = "rad*s/m", min = 0.0)]
    pub widening: f32,
    /// For players whom movement of the view makes unwell: no lag behind the target and no
    /// widening.
    pub reduced_motion: bool,
    /// The angle of view now, for drawing. The camera keeps it.
    #[field(units = "rad")]
    pub view_now: f32,
    /// How far behind it is now. The camera keeps it.
    #[field(units = "m")]
    pub length: f32,
    /// The point looked at now. The camera keeps it.
    #[field(units = "m")]
    pub looking_at: [f64; 3],
    /// Where the target was last tick. The camera keeps it.
    #[field(units = "m")]
    pub last: [f64; 3],
    /// The values it keeps are filled. The camera keeps it.
    pub started: bool,
    /// How far to the side of the target it stands, over its shoulder: right is positive.
    #[field(units = "m")]
    pub shoulder: f32,
    /// How fast it swings round to behind the way the target faces; 0 leaves `yaw` to the game.
    #[field(units = "1/s", min = 0.0)]
    pub turn_with: f32,
    /// What is added to the way the target faces, its +z as vehicles have it, before swinging
    /// behind it: half a turn for things whose front is -z.
    #[field(units = "rad")]
    pub heading_offset: f32,
    /// Another to keep in view, as the other fighter: it looks at the point between the two,
    /// from the side it is already on.
    pub second: StableId,
    /// How much farther back it stands for each m between the two, at least `distance`.
    #[field(units = "1", min = 0.0)]
    pub apart: f32,
    /// How hard it shakes now; the game sets it and it dies away.
    #[field(units = "rad", min = 0.0, max = 0.5)]
    pub shake: f32,
    /// How far up it is knocked now, as by a gun; the game sets it and it dies away.
    #[field(units = "rad", min = -1.0, max = 1.0)]
    pub kick: f32,
    /// The share of shake and kick that dies away in a second, many times over.
    #[field(units = "1/s", min = 0.0)]
    pub settle: f32,
}

impl Default for FollowCamera {
    fn default() -> Self {
        FollowCamera {
            target: StableId::default(),
            yaw: 0.0,
            pitch: 0.12,
            distance: 4.0,
            height: 0.7,
            radius: 0.25,
            ease_out: 4.0,
            follow: 0.0,
            first_person: false,
            field_of_view: 1.05,
            widening: 0.0,
            reduced_motion: false,
            view_now: 1.05,
            length: 0.0,
            looking_at: [0.0; 3],
            last: [0.0; 3],
            started: false,
            shoulder: 0.0,
            turn_with: 0.0,
            heading_offset: 0.0,
            second: StableId::default(),
            apart: 1.0,
            shake: 0.0,
            kick: 0.0,
            settle: 8.0,
        }
    }
}

/// A shot: fixed where `from` is `to`, or moving from one to the other, gently at both ends,
/// while it looks at a point or at a thing. To cut to it, give its [`Viewpoint`] the higher
/// priority.
///
/// ```
/// use valkyrie_physics::camera::CameraShot;
///
/// let gate = CameraShot { from: [0.0, 3.0, -8.0], to: [0.0, 3.0, -3.0], seconds: 4.0, ..Default::default() };
/// assert_eq!(gate.start, 0);
/// ```
#[derive(Component, Clone, Copy, PartialEq, Debug, Default)]
pub struct CameraShot {
    /// Where it begins.
    #[field(units = "m")]
    pub from: [f64; 3],
    /// Where it ends.
    #[field(units = "m")]
    pub to: [f64; 3],
    /// The point it looks at, unless `target` is set.
    #[field(units = "m")]
    pub look_at: [f64; 3],
    /// What it looks at, if anything.
    pub target: StableId,
    /// The tick it began.
    #[field(units = "tick")]
    pub start: u64,
    /// How long it takes from `from` to `to`; 0 is there at once.
    #[field(units = "s", min = 0.0)]
    pub seconds: f32,
}

/// Registers [`FollowCamera`] and [`CameraShot`].
///
/// ```
/// use valkyrie_ecs::World;
///
/// let mut world = World::new(1);
/// valkyrie_physics::camera::register(&mut world)?;
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub fn register(world: &mut World) -> Result<()> {
    world.register::<FollowCamera>()?;
    world.register::<CameraShot>().map(drop)
}

/// Adds `physics.camera` in `Stage::Camera`, so that it sees where everything went.
///
/// ```
/// use valkyrie_ecs::Schedule;
///
/// valkyrie_physics::camera::add_systems(&mut Schedule::new());
/// ```
pub fn add_systems(schedule: &mut Schedule) {
    schedule.add_exclusive("physics.camera", follow).in_stage(Stage::Camera);
}

fn follow(world: &mut World) -> Result<()> {
    let seconds = world.clock().step_seconds();
    let tick = world.clock().tick().0;
    let mut all: Vec<(StableId, FollowCamera)> = Vec::new();
    world.query::<(StableId, &FollowCamera, &Transform)>()?.for_each_page(|(ids, cameras, _)| {
        all.extend(ids.iter().copied().zip(cameras.iter().copied()));
    });
    all.sort_by_key(|c| c.0);
    for (id, mut camera) in all {
        usable(world, id, &camera)?;
        let Some(target) = placed(world, camera.target) else { continue };
        let at = target.position;
        let second = placed(world, camera.second).map(|t| t.position);
        let speed = if camera.started {
            let moved: f64 = (0..3).map(|i| (at[i] - camera.last[i]).powi(2)).sum();
            (moved.sqrt() / f64::from(seconds)) as f32
        } else {
            0.0
        };
        camera.last = at;

        let mut distance = camera.distance;
        let mut pivot = at;
        if let Some(other) = second {
            pivot = std::array::from_fn(|i| (at[i] + other[i]) * 0.5);
            let (x, z) = ((other[0] - at[0]) as f32, (other[2] - at[2]) as f32);
            let between = x.hypot(z);
            if between > 0.05 {
                // At right angles to the line between the two, whichever way is nearer.
                let across = z.atan2(-x);
                let mut swing = turn_between(camera.yaw, across);
                if swing.abs() > FRAC_PI_2 {
                    swing = turn_between(camera.yaw, across + PI);
                }
                camera.yaw = turn_between(0.0, camera.yaw + swing);
            }
            distance = distance.max(between * camera.apart);
        } else if camera.turn_with > 0.0 {
            let ahead = Quat::from_array(target.rotation) * Vec3::Z;
            if ahead.x.hypot(ahead.z) > 0.1 {
                let heading = ahead.x.atan2(ahead.z) + camera.heading_offset;
                let snap = !camera.started || camera.reduced_motion;
                let share = if snap { 1.0 } else { (camera.turn_with * seconds).min(1.0) };
                camera.yaw = turn_between(0.0, camera.yaw + turn_between(camera.yaw, heading) * share);
            }
        }

        pivot[1] += f64::from(camera.height);
        let catch_up = f64::from((camera.follow * seconds).min(1.0));
        camera.looking_at = if !camera.started || camera.follow == 0.0 || camera.reduced_motion || camera.first_person {
            pivot
        } else {
            std::array::from_fn(|i| camera.looking_at[i] + (pivot[i] - camera.looking_at[i]) * catch_up)
        };

        let turn = Quat::from_rotation_y(camera.yaw) * Quat::from_rotation_x(camera.pitch);
        let back = turn * Vec3::new(0.0, 0.0, -1.0);
        // Out to the side first, then back from there, so that neither goes into a wall.
        let mut from = camera.looking_at;
        if !camera.first_person && camera.shoulder != 0.0 {
            let right = Quat::from_rotation_y(camera.yaw) * Vec3::new(-1.0, 0.0, 0.0);
            let way = right * camera.shoulder.signum();
            let side = clear_way(world, &camera, from, way, camera.shoulder.abs());
            from = along(from, way * side);
        }
        camera.length = if camera.first_person {
            0.0
        } else {
            let clear = clear_way(world, &camera, from, back, distance);
            if !camera.started || clear < camera.length {
                clear
            } else {
                clear.min(camera.length + camera.ease_out * seconds)
            }
        };
        let widen = if camera.reduced_motion { 0.0 } else { (camera.widening * speed).min(0.35) };
        // Well short of half a turn, past which there is no picture.
        camera.view_now = (camera.field_of_view + widen).min(WIDEST);

        // Shake and kick turn the eye and leave it where it is.
        let (mut yaw, mut pitch) = (camera.yaw, camera.pitch);
        if !camera.reduced_motion {
            yaw += camera.shake * jolt(id, tick, 0);
            pitch += camera.shake * jolt(id, tick, 1) - camera.kick;
        }
        let kept = 1.0 - (camera.settle * seconds).clamp(0.0, 1.0);
        let settled = |v: f32| if v.abs() * kept < 1e-4 { 0.0 } else { v * kept };
        camera.shake = settled(camera.shake);
        camera.kick = settled(camera.kick);
        camera.started = true;

        let Some(entity) = world.entity(id) else { continue };
        place(world, entity, along(from, back * camera.length), facing(yaw, pitch));
        widen_view(world, entity, camera.view_now);
        world.insert(entity, camera)?;
    }
    shoot(world, seconds, tick)
}

/// Moves every entity with a [`CameraShot`] to where its shot is at `tick`.
fn shoot(world: &mut World, seconds: f32, tick: u64) -> Result<()> {
    let mut all: Vec<(StableId, CameraShot)> = Vec::new();
    world.query::<(StableId, &CameraShot, &Transform)>()?.for_each_page(|(ids, shots, _)| {
        all.extend(ids.iter().copied().zip(shots.iter().copied()));
    });
    all.sort_by_key(|c| c.0);
    for (id, shot) in all {
        let gone = tick.saturating_sub(shot.start) as f64 * f64::from(seconds);
        let share = if shot.seconds > 0.0 { (gone / f64::from(shot.seconds)).min(1.0) } else { 1.0 };
        let eased = share * share * (3.0 - 2.0 * share);
        let position = std::array::from_fn(|i| shot.from[i] + (shot.to[i] - shot.from[i]) * eased);
        let numbers = shot.from.iter().chain(&shot.to).chain(&shot.look_at);
        if shot.target == id || !numbers.into_iter().all(|n| n.is_finite()) || !shot.seconds.is_finite() {
            return Err(bad(id, "a CameraShot looks at itself or has a number that is not one"));
        }
        alone(world, id)?;
        let seen = placed(world, shot.target).map_or(shot.look_at, |t| t.position);
        let to = Vec3::from_array([0, 1, 2].map(|i| (seen[i] - position[i]) as f32));
        let Some(entity) = world.entity(id) else { continue };
        let Some(before) = world.get::<Transform>(entity).map(|t| Quat::from_array(t.rotation)) else { continue };
        let far = to.length();
        let turned = if far > 1e-4 { facing(to.x.atan2(to.z), (-to.y / far).clamp(-1.0, 1.0).asin()) } else { before };
        place(world, entity, position, turned);
    }
    Ok(())
}

/// How far a ball of the camera's room gets from `from` along `way`, at most `far`.
fn clear_way(world: &World, camera: &FollowCamera, from: [f64; 3], way: Vec3, far: f32) -> f32 {
    let from = WorldPos::new(from[0], from[1], from[2]);
    let ray = Ray { from, direction: way.to_array(), distance: far, ignore: camera.target, ..Ray::default() };
    let probe = Probe::Sphere { radius: camera.radius };
    // Between two that stand close, the eye starts inside them both.
    let hit = world.resource::<Physics>().and_then(|p| p.sweep_past(probe, ray, camera.second));
    hit.map_or(far, |h| h.distance)
}

/// The widest a rig sees from top to bottom, in radians.
const WIDEST: f32 = 3.0;

/// Where an entity is in the world, through its parents, as their places are now:
/// `GlobalTransform` is only brought up to date at the end of the tick.
fn placed(world: &World, id: StableId) -> Option<GlobalTransform> {
    let mut entity = world.entity(id)?;
    let mut local = *world.get::<Transform>(entity)?;
    let mut chain = Vec::new();
    // Deeper than any scene, so that a loop of parents ends too.
    for _ in 0..64 {
        chain.push(local);
        let parent = world.get::<Parent>(entity).map(|p| p.entity).filter(|p| !p.is_none());
        let Some(parent) = parent.and_then(|p| world.entity(p)) else { break };
        entity = parent;
        local = world.get::<Transform>(entity).copied().unwrap_or_default();
    }
    Some(chain.iter().rev().fold(GlobalTransform::default(), |above, local| compose(&above, local)))
}

fn bad(id: StableId, what: &str) -> Error {
    let fix = "give the camera no Parent, name another as its target and second, and write real numbers";
    Error::new("physics.bad_camera", what, fix).with_entity(id)
}

/// The camera itself must have no parent: the rig writes where it is in the world.
fn alone(world: &World, id: StableId) -> Result<()> {
    let parent = world.entity(id).and_then(|e| world.get::<Parent>(e)).is_some_and(|p| !p.entity.is_none());
    if parent {
        return Err(bad(id, "a camera rig's entity has a Parent"));
    }
    Ok(())
}

fn usable(world: &World, id: StableId, c: &FollowCamera) -> Result<()> {
    alone(world, id)?;
    if c.target == id || c.second == id {
        return Err(bad(id, "a FollowCamera names itself as what it follows"));
    }
    let small = [c.yaw, c.pitch, c.distance, c.height, c.radius, c.ease_out, c.follow, c.field_of_view, c.widening];
    let more = [c.view_now, c.length, c.shoulder, c.turn_with, c.heading_offset, c.apart, c.shake, c.kick, c.settle];
    let large = c.looking_at.iter().chain(&c.last);
    if !small.iter().chain(&more).all(|n| n.is_finite()) || !large.into_iter().all(|n| n.is_finite()) {
        return Err(bad(id, "a FollowCamera has a number that is not one"));
    }
    Ok(())
}

fn along(from: [f64; 3], by: Vec3) -> [f64; 3] {
    [from[0] + f64::from(by.x), from[1] + f64::from(by.y), from[2] + f64::from(by.z)]
}

/// The rotation of an eye that looks `yaw` left of +z and `pitch` down: an eye's north is -z.
fn facing(yaw: f32, pitch: f32) -> Quat {
    Quat::from_rotation_y(yaw) * Quat::from_rotation_x(pitch) * Quat::from_rotation_y(PI)
}

/// The shorter turn from one heading to another, from minus to plus half a turn.
fn turn_between(from: f32, to: f32) -> f32 {
    let turn = (to - from).rem_euclid(TAU);
    if turn > PI { turn - TAU } else { turn }
}

/// A number from -1 to 1, the same for the same camera, tick and `which`.
fn jolt(id: StableId, tick: u64, which: u64) -> f32 {
    let mut hash = Hasher64::new();
    hash.write_u64(id.get());
    hash.write_u64(tick);
    hash.write_u64(which);
    (hash.finish() >> 40) as f32 / (1_u32 << 23) as f32 - 1.0
}

fn place(world: &mut World, entity: valkyrie_ecs::Entity, position: [f64; 3], rotation: Quat) {
    if let Some(at) = world.get_mut::<Transform>(entity) {
        at.position = position;
        at.rotation = rotation.to_array();
    }
}

/// Tells the eye how wide to see: `tall` is the angle from top to bottom of a 16 by 9 picture.
fn widen_view(world: &mut World, entity: valkyrie_ecs::Entity, tall: f32) {
    let across = (2.0 * ((tall * 0.5).tan() * 16.0 / 9.0).atan()).to_degrees().clamp(1.0, 170.0);
    if world.get::<Viewpoint>(entity).is_some_and(|v| v.fov_degrees != across)
        && let Some(view) = world.get_mut::<Viewpoint>(entity)
    {
        view.fov_degrees = across;
    }
}
