//! A camera that follows something without going into walls. A game that wants it calls
//! [`register`] and [`add_systems`]; it moves every entity with a [`FollowCamera`] and a
//! `Transform` after the physics step. The camera looks along its own +z.

use crate::Physics;
use crate::query::{Probe, Ray};
use valkyrie_core::{Quat, Result, StableId, Vec3, WorldPos};
use valkyrie_ecs::{Component, Schedule, World};
use valkyrie_engine::{InStage, Stage};
use valkyrie_scene::Transform;

/// Follows `target`. `yaw` and `pitch` are the game's to set, from a mouse or a stick.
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
        }
    }
}

/// Registers [`FollowCamera`].
///
/// ```
/// use valkyrie_ecs::World;
///
/// let mut world = World::new(1);
/// valkyrie_physics::camera::register(&mut world)?;
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub fn register(world: &mut World) -> Result<()> {
    world.register::<FollowCamera>().map(drop)
}

/// Adds `physics.camera` in `Stage::PostPhysics`, so that it sees where things went.
///
/// ```
/// use valkyrie_ecs::Schedule;
///
/// valkyrie_physics::camera::add_systems(&mut Schedule::new());
/// ```
pub fn add_systems(schedule: &mut Schedule) {
    schedule.add_exclusive("physics.camera", follow).in_stage(Stage::PostPhysics);
}

fn follow(world: &mut World) -> Result<()> {
    let seconds = world.clock().step_seconds() as f32;
    let mut all: Vec<(StableId, FollowCamera)> = Vec::new();
    world.query::<(StableId, &FollowCamera, &Transform)>()?.for_each_page(|(ids, cameras, _)| {
        all.extend(ids.iter().copied().zip(cameras.iter().copied()));
    });
    all.sort_by_key(|c| c.0);
    for (id, mut camera) in all {
        let target = world.entity(camera.target).and_then(|e| world.get::<Transform>(e)).map(|t| t.position);
        let Some(target) = target else { continue };
        let speed = if camera.started {
            let moved: f64 = (0..3).map(|i| (target[i] - camera.last[i]).powi(2)).sum();
            (moved.sqrt() / f64::from(seconds)) as f32
        } else {
            0.0
        };
        camera.last = target;

        let pivot = [target[0], target[1] + f64::from(camera.height), target[2]];
        let catch_up = f64::from((camera.follow * seconds).min(1.0));
        camera.looking_at = if !camera.started || camera.follow == 0.0 || camera.reduced_motion || camera.first_person {
            pivot
        } else {
            std::array::from_fn(|i| camera.looking_at[i] + (pivot[i] - camera.looking_at[i]) * catch_up)
        };

        let turn = Quat::from_rotation_y(camera.yaw) * Quat::from_rotation_x(camera.pitch);
        let back = turn * Vec3::new(0.0, 0.0, -1.0);
        let from = WorldPos::new(camera.looking_at[0], camera.looking_at[1], camera.looking_at[2]);
        camera.length = if camera.first_person {
            0.0
        } else {
            let ray = Ray {
                from,
                direction: back.to_array(),
                distance: camera.distance,
                ignore: camera.target,
                ..Ray::default()
            };
            let probe = Probe::Sphere { radius: camera.radius };
            let hit = world.resource::<Physics>().and_then(|p| p.sweeps(probe, &[ray])[0]);
            let clear = hit.map_or(camera.distance, |h| h.distance);
            if !camera.started || clear < camera.length {
                clear
            } else {
                clear.min(camera.length + camera.ease_out * seconds)
            }
        };
        let widen = if camera.reduced_motion { 0.0 } else { (camera.widening * speed).min(0.35) };
        camera.view_now = camera.field_of_view + widen;
        camera.started = true;

        let Some(entity) = world.entity(id) else { continue };
        let back = back * camera.length;
        let position = [
            camera.looking_at[0] + f64::from(back.x),
            camera.looking_at[1] + f64::from(back.y),
            camera.looking_at[2] + f64::from(back.z),
        ];
        if let Some(at) = world.get_mut::<Transform>(entity) {
            at.position = position;
            at.rotation = turn.to_array();
        }
        world.insert(entity, camera)?;
    }
    Ok(())
}
