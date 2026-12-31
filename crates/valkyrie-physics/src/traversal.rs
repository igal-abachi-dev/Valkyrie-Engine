//! Moves for a character beyond walking and jumping: swinging on a rope, running along a wall
//! and pulling itself up onto a ledge. A game that wants them calls [`register`] and
//! [`add_systems`]; each move applies to the characters that have its component.
//!
//! They are game code on top of the character and the physics queries: each one writes
//! [`CharacterMotion`] for the coming step.

use crate::Physics;
use crate::components::{Character, CharacterControl, CharacterMotion, CharacterState, RigidBody};
use crate::query::{Probe, Ray};
use valkyrie_core::{Result, StableId, Vec3, WorldPos};
use valkyrie_ecs::{Component, Schedule, World};
use valkyrie_engine::{InStage, Stage};
use valkyrie_scene::Transform;

/// A rope from a fixed point to the character. Set `attached` to take hold and clear it to let
/// go; the character flies on with the speed it had.
#[derive(Component, Clone, Copy, Default, PartialEq, Debug)]
pub struct RopeSwing {
    /// Holding on.
    pub attached: bool,
    /// Where the rope is fixed.
    #[field(units = "m")]
    pub anchor: [f64; 3],
    /// The longest the rope gets; shorter distances hang slack.
    #[field(units = "m", min = 0.0)]
    pub length: f32,
    /// The speed of the swing. The move keeps it.
    #[field(units = "m/s")]
    pub velocity: [f32; 3],
    /// What was asked of the character last tick, to notice a wall. The move keeps it.
    #[field(units = "m/s")]
    pub asked: [f32; 3],
    /// `velocity` holds a swing in progress. The move keeps it.
    pub swinging: bool,
}

/// Runs along a wall it has jumped beside, held up for a while. Walk forward next to a wall
/// and jump; set `CharacterControl::jump` again to leap off.
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct WallRun {
    /// The longest a run lasts.
    #[field(units = "s", min = 0.0)]
    pub duration: f32,
    /// How much of gravity acts while running: 0 keeps the height, 1 falls as usual.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub gravity_share: f32,
    /// How far from its side a wall is still run on.
    #[field(units = "m", min = 0.0)]
    pub reach: f32,
    /// On a wall now. The move keeps it.
    pub running: bool,
    /// Time of this run. The move keeps it.
    #[field(units = "s", min = 0.0)]
    pub used: f32,
    /// No more running until it has landed. The move keeps it.
    pub spent: bool,
    /// The push off the wall, until it lands. The move keeps it.
    #[field(units = "m/s")]
    pub away: [f32; 3],
}

impl Default for WallRun {
    fn default() -> Self {
        WallRun {
            duration: 1.2,
            gravity_share: 0.25,
            reach: 0.35,
            running: false,
            used: 0.0,
            spent: false,
            away: [0.0; 3],
        }
    }
}

/// Catches an edge ahead while in the air and climbs onto it. The edge must be fixed, with
/// floor for a body's width beyond it and room to stand.
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct LedgeGrab {
    /// The highest edge above its feet that its hands reach.
    #[field(units = "m", min = 0.0)]
    pub reach: f32,
    /// How long climbing up takes.
    #[field(units = "s", min = 0.02)]
    pub climb_time: f32,
    /// How far through a climb it is, 0 when not climbing. The move keeps it.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub progress: f32,
    /// Where the climb started. The move keeps it.
    #[field(units = "m")]
    pub from: [f64; 3],
    /// Where it ends. The move keeps it.
    #[field(units = "m")]
    pub to: [f64; 3],
}

impl Default for LedgeGrab {
    fn default() -> Self {
        LedgeGrab { reach: 2.3, climb_time: 0.4, progress: 0.0, from: [0.0; 3], to: [0.0; 3] }
    }
}

/// Registers the moves' components.
///
/// ```
/// use valkyrie_ecs::World;
///
/// let mut world = World::new(1);
/// valkyrie_physics::traversal::register(&mut world)?;
/// assert!(world.registry().named("RopeSwing").is_ok());
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub fn register(world: &mut World) -> Result<()> {
    world.register::<RopeSwing>()?;
    world.register::<WallRun>()?;
    world.register::<LedgeGrab>()?;
    Ok(())
}

/// Adds `physics.traversal` in `Stage::Game`, before the step that moves the characters. A
/// game's own systems that steer characters should run before it.
///
/// ```
/// use valkyrie_ecs::Schedule;
///
/// valkyrie_physics::traversal::add_systems(&mut Schedule::new());
/// ```
pub fn add_systems(schedule: &mut Schedule) {
    schedule.add_exclusive("physics.traversal", moves).in_stage(Stage::Game);
}

/// One character with a move, as the tick found it.
#[derive(Clone, Copy)]
struct Body {
    id: StableId,
    character: Character,
    control: CharacterControl,
    state: CharacterState,
    position: [f64; 3],
}

impl Body {
    fn up(&self) -> Vec3 {
        Vec3::from(self.character.up).normalize_or(Vec3::Y)
    }

    /// The walk asked for, along the ground.
    fn walk(&self) -> Vec3 {
        let walk = Vec3::from(self.control.walk);
        walk - self.up() * walk.dot(self.up())
    }

    /// From the middle of the capsule to the soles.
    fn half(&self) -> f32 {
        self.character.half_height + self.character.radius + 0.03
    }
}

fn point(at: [f64; 3], by: Vec3) -> [f64; 3] {
    [at[0] + f64::from(by.x), at[1] + f64::from(by.y), at[2] + f64::from(by.z)]
}

fn between(from: [f64; 3], to: [f64; 3]) -> Vec3 {
    Vec3::new((to[0] - from[0]) as f32, (to[1] - from[1]) as f32, (to[2] - from[2]) as f32)
}

fn swing(rope: &mut RopeSwing, body: &mut Body, seconds: f32) -> Option<Vec3> {
    if !rope.attached {
        if rope.swinging {
            // Letting go: it flies on as it was going.
            rope.swinging = false;
            let velocity = Vec3::from(rope.velocity);
            let rise = velocity.dot(body.up());
            body.control.walk = (velocity - body.up() * rise).to_array();
            body.state.rise = rise;
        }
        return None;
    }
    let achieved = Vec3::from(body.state.velocity);
    let blocked = (achieved - Vec3::from(rope.asked)).length() > 0.05;
    let mut velocity = if rope.swinging && !blocked { Vec3::from(rope.velocity) } else { achieved };
    let anchor = between(body.position, rope.anchor);
    let fall = body.up() * -body.character.gravity;
    // Smaller steps than a tick, so that the swing does not lose its height.
    let step = seconds / 4.0;
    let mut at = Vec3::ZERO;
    for _ in 0..4 {
        velocity += fall * step;
        let mut to = at + velocity * step;
        if (to - anchor).length() > rope.length {
            to = anchor + (to - anchor).normalize_or(Vec3::Y) * rope.length;
        }
        velocity = (to - at) / step;
        at = to;
    }
    let asked = at / seconds;
    (rope.velocity, rope.asked, rope.swinging) = (velocity.to_array(), asked.to_array(), true);
    Some(asked)
}

fn wall_run(run: &mut WallRun, body: &mut Body, physics: &Physics, seconds: f32) -> Option<Vec3> {
    if body.state.grounded {
        (run.running, run.used, run.spent, run.away) = (false, 0.0, false, [0.0; 3]);
        return None;
    }
    let (up, walk) = (body.up(), body.walk());
    let fall = body.character.gravity * seconds;
    if run.away != [0.0; 3] {
        body.state.rise -= fall;
        return Some(walk + Vec3::from(run.away) + up * body.state.rise);
    }
    if run.spent || walk.length() < 2.0 {
        run.running = false;
        return None;
    }
    let side = walk.normalize_or(Vec3::Z).cross(up);
    let ray = |way: Vec3| Ray {
        from: WorldPos::new(body.position[0], body.position[1], body.position[2]),
        direction: way.to_array(),
        distance: body.character.radius + run.reach,
        ignore: body.id,
        ..Ray::default()
    };
    let hits = physics.raycasts(&[ray(side), ray(-side)]);
    let wall = [side, -side]
        .into_iter()
        .zip(hits)
        .find(|(_, hit)| hit.is_some_and(|h| Vec3::from(h.normal).dot(up).abs() < 0.2));
    if wall.is_some() && !run.running {
        run.running = true;
        body.state.rise = body.state.rise.clamp(0.0, 2.0);
    }
    if !run.running {
        return None;
    }
    let Some((toward, _)) = wall.filter(|_| run.used <= run.duration) else {
        (run.running, run.spent) = (false, true);
        return None;
    };
    if body.control.jump > 0.0 {
        (run.running, run.spent, run.away) = (false, true, (toward * -4.0).to_array());
        body.state.rise = body.control.jump;
        body.control.jump = 0.0;
        return Some(walk + Vec3::from(run.away) + up * body.state.rise);
    }
    run.used += seconds;
    body.state.rise -= fall * run.gravity_share;
    Some(walk + toward + up * body.state.rise)
}

/// Where to stand on an edge within reach ahead, if there is one.
fn find_ledge(grab: &LedgeGrab, body: &Body, world: &World, physics: &Physics) -> Option<[f64; 3]> {
    let (up, forward) = (body.up(), body.walk().normalize_or(Vec3::ZERO));
    if forward == Vec3::ZERO {
        return None;
    }
    let radius = body.character.radius;
    let feet = point(body.position, up * -body.half());
    let above = point(feet, forward * (radius + 0.45) + up * grab.reach);
    let down = |from: [f64; 3]| Ray {
        from: WorldPos::new(from[0], from[1], from[2]),
        direction: (-up).to_array(),
        distance: grab.reach - 0.5,
        ignore: body.id,
        ..Ray::default()
    };
    let hits = physics.raycasts(&[down(above), down(point(above, forward * 0.25))]);
    let (top, beyond) = (hits[0]?, hits[1]?);
    let fixed = world.entity(top.entity).is_some_and(|e| world.get::<RigidBody>(e).is_none());
    if !fixed || top.distance <= 0.0 || Vec3::from(top.normal).dot(up) < 0.7 {
        return None;
    }
    // The floor must carry on for a body's width: the top of a thin wall is no place to stand.
    if (beyond.distance - top.distance).abs() > 0.2 {
        return None;
    }
    let stand = point(above, up * -top.distance);
    let middle = point(stand, up * (body.half() + 0.02));
    let shape = Probe::Capsule { radius, half_height: body.character.half_height };
    let room = physics.overlaps(shape, &[WorldPos::new(middle[0], middle[1], middle[2])], u32::MAX);
    room[0].iter().all(|&other| other == body.id).then(|| point(stand, up * body.half()))
}

fn climb(grab: &mut LedgeGrab, body: &mut Body, world: &World, physics: &Physics, seconds: f32) -> Option<Vec3> {
    if grab.progress == 0.0 {
        if body.state.grounded {
            return None;
        }
        grab.to = find_ledge(grab, body, world, physics)?;
        grab.from = body.position;
    }
    grab.progress = (grab.progress + seconds / grab.climb_time).min(1.0);
    // Up first, then over the edge.
    let way = between(grab.from, grab.to);
    let up = body.up();
    let high = way.dot(up) + 0.05;
    let along = way - up * way.dot(up);
    let a = grab.progress;
    let offset = up * (high * (a / 0.6).min(1.0)) + along * ((a - 0.6) / 0.4).max(0.0);
    body.position = point(grab.from, offset);
    if grab.progress >= 1.0 {
        grab.progress = 0.0;
        body.state.rise = 0.0;
        return None;
    }
    Some(Vec3::ZERO)
}

fn moves(world: &mut World) -> Result<()> {
    let seconds = world.clock().step_seconds() as f32;
    let mut all: Vec<(Body, Option<RopeSwing>, Option<WallRun>, Option<LedgeGrab>)> = Vec::new();
    world.query::<(StableId, &Transform, &Character, &CharacterControl, &CharacterState)>()?.for_each_page(
        |(ids, at, characters, controls, states)| {
            all.extend((0..ids.len()).map(|row| {
                let body = Body {
                    id: ids[row],
                    character: characters[row],
                    control: controls[row],
                    state: states[row],
                    position: at[row].position,
                };
                (body, None, None, None)
            }));
        },
    );
    all.sort_by_key(|(body, ..)| body.id);
    for (body, rope, wall, ledge) in &mut all {
        let Some(entity) = world.entity(body.id) else { continue };
        *rope = world.get::<RopeSwing>(entity).copied();
        *wall = world.get::<WallRun>(entity).copied();
        *ledge = world.get::<LedgeGrab>(entity).copied();
    }

    for (mut body, mut rope, mut wall, mut ledge) in all {
        if rope.is_none() && wall.is_none() && ledge.is_none() {
            continue;
        }
        let was = body;
        let physics = world.resource::<Physics>().ok_or_else(|| {
            let fix = "call valkyrie_physics::register in Game::register";
            valkyrie_core::Error::new("physics.not_registered", "physics is not registered", fix)
        })?;
        // A climb wins over a swing, and a swing over a wall.
        let mut velocity = ledge.as_mut().and_then(|g| climb(g, &mut body, world, physics, seconds));
        if velocity.is_none() {
            velocity = rope.as_mut().and_then(|r| swing(r, &mut body, seconds));
        }
        if velocity.is_none() {
            velocity = wall.as_mut().and_then(|w| wall_run(w, &mut body, physics, seconds));
        }

        let Some(entity) = world.entity(body.id) else { continue };
        if let Some(rope) = rope {
            world.insert(entity, rope)?;
        }
        if let Some(wall) = wall {
            world.insert(entity, wall)?;
        }
        if let Some(ledge) = ledge {
            world.insert(entity, ledge)?;
        }
        if body.control != was.control {
            world.insert(entity, body.control)?;
        }
        if body.state != was.state {
            world.insert(entity, body.state)?;
        }
        if body.position != was.position
            && let Some(at) = world.get_mut::<Transform>(entity)
        {
            at.position = body.position;
        }
        if let Some(velocity) = velocity {
            world.insert(entity, CharacterMotion { active: true, velocity: velocity.to_array() })?;
        }
    }
    Ok(())
}
