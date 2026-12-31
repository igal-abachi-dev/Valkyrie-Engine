//! `native/physics/shim.h`, field for field. Nothing outside this crate sees it.

use std::ffi::{c_char, c_void};

#[repr(C)]
pub struct Scene {
    _opaque: [u8; 0],
}

pub type Submit = extern "C" fn(context: *mut c_void, task: *mut c_void);

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Pose {
    pub position: [f32; 3],
    pub rotation: [f32; 4],
}

impl Default for Pose {
    fn default() -> Self {
        Pose { position: [0.0; 3], rotation: [0.0, 0.0, 0.0, 1.0] }
    }
}

#[cfg(test)]
pub(crate) const WARNING: u32 = 0;
#[cfg(test)]
pub(crate) const ERROR: u32 = 1;
pub const BOX: u32 = 0;
pub const SPHERE: u32 = 1;
pub const CAPSULE: u32 = 2;
pub const HULL: u32 = 3;
pub const MESH: u32 = 4;
pub const HEIGHT_FIELD: u32 = 5;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Shape {
    pub kind: u32,
    pub half: [f32; 3],
    pub radius: f32,
    pub half_height: f32,
    pub offset: [f32; 3],
    pub points: *const f32,
    pub point_count: u32,
    pub indices: *const u32,
    pub index_count: u32,
    pub heights: *const f32,
    pub columns: u32,
    pub rows: u32,
    pub spacing: f32,
}

/// One more shape of a body, with its own surface and layers.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Part {
    pub shape: Shape,
    pub pose: Pose,
    pub friction: f32,
    pub restitution: f32,
    pub layer: u32,
    pub ignores: u32,
}

pub const STATIC: u32 = 0;
pub const KINEMATIC: u32 = 1;
pub const DYNAMIC: u32 = 2;
pub const WEIGHTLESS: u32 = 1;
pub const ALWAYS_AWAKE: u32 = 2;
pub const TRIGGER: u32 = 4;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Body {
    pub key: u64,
    pub motion: u32,
    pub flags: u32,
    pub pose: Pose,
    pub linear: [f32; 3],
    pub angular: [f32; 3],
    pub mass: f32,
    pub density: f32,
    pub linear_damping: f32,
    pub angular_damping: f32,
    pub friction: f32,
    pub restitution: f32,
    pub layer: u32,
    pub ignores: u32,
    pub locks: u32,
    pub centre: [f32; 3],
    pub inertia: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Motion {
    pub centre: [f32; 3],
    pub rotation: [f32; 4],
    pub linear: [f32; 3],
    pub angular: [f32; 3],
    pub inverse_mass: f32,
    pub inverse_inertia: [f32; 9],
    pub asleep: u32,
}

pub const CAST_RAY: u32 = 0;
pub const CAST_SPHERE: u32 = 1;
pub const CAST_CYLINDER: u32 = 2;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct WheelCast {
    pub kind: u32,
    pub radius: f32,
    pub half_width: f32,
    pub origin: [f32; 3],
    pub rotation: [f32; 4],
    pub direction: [f32; 3],
    pub length: f32,
    pub up: [f32; 3],
    pub min_up: f32,
    pub ignore: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Ground {
    pub key: u64,
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub distance: f32,
    pub friction: f32,
}

pub const FIXED: u32 = 0;
pub const HINGE: u32 = 1;
pub const SLIDER: u32 = 2;
pub const BALL: u32 = 3;
pub const DISTANCE: u32 = 4;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Joint {
    pub key: u64,
    pub kind: u32,
    pub first: i32,
    pub second: i32,
    pub frame_first: Pose,
    pub frame_second: Pose,
    pub lower: f32,
    pub upper: f32,
    pub motor_speed: f32,
    pub motor_force: f32,
    pub stiffness: f32,
    pub damping: f32,
    pub break_force: f32,
    pub break_torque: f32,
    pub contact: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct State {
    pub key: u64,
    pub handle: i32,
    pub asleep: u32,
    pub pose: Pose,
    pub linear: [f32; 3],
    pub angular: [f32; 3],
    pub time_left: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Contact {
    pub a: u64,
    pub b: u64,
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub impulse: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Pair {
    pub a: u64,
    pub b: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Trigger {
    pub trigger: u64,
    pub other: u64,
    pub entered: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Ray {
    pub from: [f32; 3],
    pub direction: [f32; 3],
    pub distance: f32,
    pub ignore: u64,
    pub also: u64,
    pub layers: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Hit {
    pub key: u64,
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub distance: f32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Probe {
    pub kind: u32,
    pub half: [f32; 3],
    pub radius: f32,
    pub half_height: f32,
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
pub struct Character {
    pub radius: f32,
    pub half_height: f32,
    pub step_height: f32,
    pub slope_limit: f32,
    pub up: [f32; 3],
    pub layer: u32,
    pub ignores: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Moved {
    pub position: [f32; 3],
    pub grounded: u32,
    pub ceiling: u32,
    pub sides: u32,
    pub standing_on: u64,
}

unsafe extern "C" {
    pub fn vp_create(gravity: *const f32, submit: Submit, context: *mut c_void, workers: u32) -> *mut Scene;
    pub fn vp_release(scene: *mut Scene);
    pub fn vp_run_task(scene: *const Scene, task: *mut c_void);
    #[cfg(test)]
    pub fn vp_say(scene: *mut Scene, severity: u32, text: *const c_char);
    pub fn vp_errors(scene: *mut Scene, out: *mut c_char, capacity: u32, key: *mut u64) -> u32;
    pub fn vp_add_body(
        scene: *mut Scene,
        body: *const Body,
        shape: *const Shape,
        parts: *const Part,
        part_count: u32,
    ) -> i32;
    pub fn vp_remove_body(scene: *mut Scene, handle: i32);
    pub fn vp_set_pose(scene: *mut Scene, handle: i32, pose: *const Pose);
    pub fn vp_set_velocity(scene: *mut Scene, handle: i32, linear: *const f32, angular: *const f32);
    pub fn vp_set_sleep(scene: *mut Scene, handle: i32, asleep: u32, time_left: f32, report: u32);
    pub fn vp_set_target(scene: *mut Scene, handle: i32, pose: *const Pose);
    pub fn vp_set_weightless(scene: *mut Scene, handle: i32, weightless: u32);
    pub fn vp_set_gravity(scene: *mut Scene, gravity: *const f32);
    pub fn vp_accelerate(scene: *mut Scene, handle: i32, acceleration: *const f32);
    pub fn vp_impulse(scene: *mut Scene, handle: i32, linear: *const f32, angular: *const f32);
    pub fn vp_begin_ragdoll(scene: *mut Scene) -> i32;
    pub fn vp_add_link(
        scene: *mut Scene,
        ragdoll: i32,
        body: *const Body,
        shape: *const Shape,
        parts: *const Part,
        part_count: u32,
        parent: i32,
        joint: *const Joint,
    ) -> i32;
    pub fn vp_end_ragdoll(scene: *mut Scene, ragdoll: i32);
    pub fn vp_add_joint(scene: *mut Scene, joint: *const Joint) -> i32;
    pub fn vp_remove_joint(scene: *mut Scene, handle: i32);
    pub fn vp_simulate(scene: *mut Scene, seconds: f32);
    pub fn vp_ready(scene: *mut Scene) -> u32;
    pub fn vp_fetch(scene: *mut Scene);
    pub fn vp_states(scene: *mut Scene, out: *mut *const State) -> u32;
    pub fn vp_contacts(scene: *mut Scene, out: *mut *const Contact) -> u32;
    pub fn vp_triggers(scene: *mut Scene, out: *mut *const Trigger) -> u32;
    pub fn vp_parted(scene: *mut Scene, out: *mut *const Pair) -> u32;
    pub fn vp_breaks(scene: *mut Scene, keys: *mut *const u64) -> u32;
    pub fn vp_raycasts(scene: *mut Scene, rays: *const Ray, count: u32, hits: *mut Hit);
    pub fn vp_sweeps(scene: *mut Scene, probe: *const Probe, rays: *const Ray, count: u32, hits: *mut Hit);
    pub fn vp_overlap(
        scene: *mut Scene,
        probe: *const Probe,
        at: *const f32,
        ignore: u64,
        layers: u32,
        keys: *mut u64,
        capacity: u32,
    ) -> u32;
    pub fn vp_motion_of(scene: *mut Scene, handle: i32, out: *mut Motion);
    pub fn vp_change_velocity(scene: *mut Scene, handle: i32, linear: *const f32, angular: *const f32);
    pub fn vp_shift_body(scene: *mut Scene, handle: i32, by: *const f32);
    pub fn vp_cast_wheel(scene: *mut Scene, cast: *const WheelCast, out: *mut Ground);
    pub fn vp_shift(scene: *mut Scene, shift: *const f32);
    pub fn vp_add_character(scene: *mut Scene, key: u64, character: *const Character, position: *const f32) -> i32;
    pub fn vp_remove_character(scene: *mut Scene, handle: i32);
    pub fn vp_place_character(scene: *mut Scene, handle: i32, position: *const f32);
    pub fn vp_move_character(scene: *mut Scene, handle: i32, displacement: *const f32, seconds: f32, out: *mut Moved);
}
