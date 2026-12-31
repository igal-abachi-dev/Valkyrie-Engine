//! One PhysX scene, owned. Every call into the shim is made here.

use crate::ffi;
use std::ffi::{CStr, c_void};
use std::ptr::NonNull;
use std::sync::Arc;
use valkyrie_core::{Error, Result, ThreadPool};

/// What PhysX's tasks are handed to.
struct Workers {
    pool: Option<Arc<ThreadPool>>,
}

impl Workers {
    fn pool(&self) -> &ThreadPool {
        self.pool.as_deref().unwrap_or_else(|| ThreadPool::global())
    }
}

/// A task on its way to a worker.
struct Task(*mut c_void);
// SAFETY: PhysX makes its tasks to be run by whichever thread its dispatcher chooses.
unsafe impl Send for Task {}

impl Task {
    fn run(self) {
        // SAFETY: the pointer came from `submit` and is run exactly once.
        unsafe { ffi::vp_run_task(self.0) }
    }
}

extern "C" fn submit(context: *mut c_void, task: *mut c_void) {
    // SAFETY: the context is the `Workers` the scene owns, which outlives every task: a step
    // does not return before its tasks have run.
    let workers = unsafe { &*context.cast::<Workers>() };
    let task = Task(task);
    workers.pool().spawn(move || task.run());
}

pub(crate) struct Scene {
    raw: NonNull<ffi::Scene>,
    workers: Box<Workers>,
}

// SAFETY: PhysX lets any thread use a scene, and every call that changes it takes `&mut`.
unsafe impl Send for Scene {}
// SAFETY: the calls that take `&self` only read, and PhysX allows any number of threads to
// read and query a scene while nothing changes it.
unsafe impl Sync for Scene {}

impl Scene {
    pub fn new(gravity: [f32; 3], pool: Option<Arc<ThreadPool>>) -> Result<Self> {
        let mut workers = Box::new(Workers { pool });
        let count = workers.pool().threads() as u32;
        let context = (&raw mut *workers).cast::<c_void>();
        // SAFETY: three floats, and a context that lives in the returned value.
        let raw = unsafe { ffi::vp_create(gravity.as_ptr(), submit, context, count) };
        let raw = NonNull::new(raw).ok_or_else(|| {
            Error::new("physics.no_start", "PhysX could not make a scene", "see that there is free memory")
        })?;
        Ok(Scene { raw, workers })
    }

    fn raw(&mut self) -> *mut ffi::Scene {
        self.raw.as_ptr()
    }

    /// The first message PhysX reported since the last call, if it reported any.
    pub fn complaint(&mut self) -> Option<String> {
        let mut text = [0i8; 256];
        // SAFETY: the buffer and its length; the shim ends the text with a zero.
        let count = unsafe { ffi::vp_errors(self.raw(), text.as_mut_ptr(), text.len() as u32) };
        // SAFETY: zero-terminated above.
        (count > 0).then(|| unsafe { CStr::from_ptr(text.as_ptr()) }.to_string_lossy().into_owned())
    }

    /// The handle of the new body, or `None` when PhysX cannot make its shape.
    pub fn add_body(&mut self, body: &ffi::Body, shape: &ffi::Shape) -> Option<i32> {
        // SAFETY: the caller's shape points into slices of the lengths it states, which live
        // through this call; the shim copies what it keeps.
        let handle = unsafe { ffi::vp_add_body(self.raw(), body, shape) };
        (handle >= 0).then_some(handle)
    }

    // Every handle below is one `add_body`, `add_joint` or `add_character` returned and that
    // has not been removed: the caller keeps them in one table that both changes go through.
    pub fn remove_body(&mut self, handle: i32) {
        // SAFETY: a live handle, see above.
        unsafe { ffi::vp_remove_body(self.raw(), handle) }
    }

    pub fn set_pose(&mut self, handle: i32, pose: &ffi::Pose) {
        // SAFETY: a live handle.
        unsafe { ffi::vp_set_pose(self.raw(), handle, pose) }
    }

    pub fn set_target(&mut self, handle: i32, pose: &ffi::Pose) {
        // SAFETY: a live handle of a kinematic body.
        unsafe { ffi::vp_set_target(self.raw(), handle, pose) }
    }

    pub fn set_velocity(&mut self, handle: i32, linear: [f32; 3], angular: [f32; 3]) {
        // SAFETY: a live handle; three floats each.
        unsafe { ffi::vp_set_velocity(self.raw(), handle, linear.as_ptr(), angular.as_ptr()) }
    }

    /// `report`: the next step reports the body although it sleeps, because the World does not
    /// say so yet.
    pub fn set_sleep(&mut self, handle: i32, asleep: bool, time_left: f32, report: bool) {
        // SAFETY: a live handle.
        unsafe { ffi::vp_set_sleep(self.raw(), handle, u32::from(asleep), time_left, u32::from(report)) }
    }

    pub fn set_weightless(&mut self, handle: i32, weightless: bool) {
        // SAFETY: a live handle.
        unsafe { ffi::vp_set_weightless(self.raw(), handle, u32::from(weightless)) }
    }

    pub fn set_gravity(&mut self, gravity: [f32; 3]) {
        // SAFETY: three floats.
        unsafe { ffi::vp_set_gravity(self.raw(), gravity.as_ptr()) }
    }

    pub fn accelerate(&mut self, handle: i32, acceleration: [f32; 3]) {
        // SAFETY: a live handle of a dynamic body; three floats.
        unsafe { ffi::vp_accelerate(self.raw(), handle, acceleration.as_ptr()) }
    }

    pub fn impulse(&mut self, handle: i32, linear: [f32; 3], angular: [f32; 3]) {
        // SAFETY: a live handle; three floats each.
        unsafe { ffi::vp_impulse(self.raw(), handle, linear.as_ptr(), angular.as_ptr()) }
    }

    pub fn begin_ragdoll(&mut self) -> Option<i32> {
        // SAFETY: a live scene.
        let ragdoll = unsafe { ffi::vp_begin_ragdoll(self.raw()) };
        (ragdoll >= 0).then_some(ragdoll)
    }

    /// `parent` and `joint` are none for the root; `ragdoll` is one not yet ended.
    pub fn add_link(
        &mut self,
        ragdoll: i32,
        body: &ffi::Body,
        shape: &ffi::Shape,
        parent: Option<(i32, &ffi::Joint)>,
    ) -> Option<i32> {
        let (parent, joint) = parent.map_or((-1, std::ptr::null()), |(p, j)| (p, std::ptr::from_ref(j)));
        // SAFETY: as for `add_body`; `parent` is a link handle of the same ragdoll, and the joint,
        // if any, lives through the call.
        let handle = unsafe { ffi::vp_add_link(self.raw(), ragdoll, body, shape, parent, joint) };
        (handle >= 0).then_some(handle)
    }

    pub fn end_ragdoll(&mut self, ragdoll: i32) {
        // SAFETY: a ragdoll `begin_ragdoll` returned, ended once.
        unsafe { ffi::vp_end_ragdoll(self.raw(), ragdoll) }
    }

    pub fn add_joint(&mut self, joint: &ffi::Joint) -> Option<i32> {
        // SAFETY: the joint's body handles are live.
        let handle = unsafe { ffi::vp_add_joint(self.raw(), joint) };
        (handle >= 0).then_some(handle)
    }

    pub fn remove_joint(&mut self, handle: i32) {
        // SAFETY: a live handle.
        unsafe { ffi::vp_remove_joint(self.raw(), handle) }
    }

    /// One step. A caller that is one of the pool's own threads works on the tasks while it
    /// waits, so that the step cannot wait for itself.
    pub fn step(&mut self, seconds: f32) {
        let raw = self.raw();
        // SAFETY: the scene is idle: the last step was fetched below.
        unsafe { ffi::vp_simulate(raw, seconds) };
        // SAFETY: a step is running.
        self.workers.pool().help_until(|| unsafe { ffi::vp_ready(raw) } != 0);
        // SAFETY: a step is running; this waits for it.
        unsafe { ffi::vp_fetch(raw) };
    }

    fn results<T>(&self, read: unsafe extern "C" fn(*mut ffi::Scene, *mut *const T) -> u32) -> &[T] {
        let mut first = std::ptr::null();
        // SAFETY: the shim fills the pointer and returns how many values are behind it.
        let count = unsafe { read(self.raw.as_ptr(), &raw mut first) };
        if count == 0 {
            return &[];
        }
        // SAFETY: the values live until a call that changes the scene, which takes `&mut`.
        unsafe { std::slice::from_raw_parts(first, count as usize) }
    }

    pub fn states(&self) -> &[ffi::State] {
        self.results(ffi::vp_states)
    }

    pub fn contacts(&self) -> &[ffi::Contact] {
        self.results(ffi::vp_contacts)
    }

    pub fn triggers(&self) -> &[ffi::Trigger] {
        self.results(ffi::vp_triggers)
    }

    pub fn breaks(&self) -> &[u64] {
        self.results(ffi::vp_breaks)
    }

    pub fn raycasts(&mut self, rays: &[ffi::Ray]) -> Vec<ffi::Hit> {
        let mut hits = vec![ffi::Hit::default(); rays.len()];
        // SAFETY: as many places as rays.
        unsafe { ffi::vp_raycasts(self.raw(), rays.as_ptr(), rays.len() as u32, hits.as_mut_ptr()) };
        hits
    }

    pub fn sweeps(&mut self, probe: &ffi::Probe, rays: &[ffi::Ray]) -> Vec<ffi::Hit> {
        let mut hits = vec![ffi::Hit::default(); rays.len()];
        // SAFETY: as many places as rays.
        unsafe { ffi::vp_sweeps(self.raw(), probe, rays.as_ptr(), rays.len() as u32, hits.as_mut_ptr()) };
        hits
    }

    pub fn overlap(&mut self, probe: &ffi::Probe, at: [f32; 3], ignore: u64, layers: u32) -> Vec<u64> {
        let mut keys = vec![0u64; 64];
        loop {
            // SAFETY: the capacity is the length of the buffer.
            let found = unsafe {
                ffi::vp_overlap(self.raw(), probe, at.as_ptr(), ignore, layers, keys.as_mut_ptr(), keys.len() as u32)
            } as usize;
            if found <= keys.len() {
                keys.truncate(found);
                return keys;
            }
            keys.resize(found, 0);
        }
    }

    /// Only reads, so it may run on several threads at once.
    pub fn motion_of(&self, handle: i32) -> ffi::Motion {
        let mut out = ffi::Motion::default();
        // SAFETY: a live body handle, one result out; the call changes nothing.
        unsafe { ffi::vp_motion_of(self.raw.as_ptr(), handle, &raw mut out) };
        out
    }

    /// Only reads, so it may run on several threads at once.
    pub fn cast_wheel(&self, cast: &ffi::WheelCast) -> ffi::Ground {
        let mut out = ffi::Ground::default();
        // SAFETY: one description in, one result out; a query changes nothing.
        unsafe { ffi::vp_cast_wheel(self.raw.as_ptr(), cast, &raw mut out) };
        out
    }

    pub fn change_velocity(&mut self, handle: i32, linear: [f32; 3], angular: [f32; 3]) {
        // SAFETY: a live body handle and two triples.
        unsafe { ffi::vp_change_velocity(self.raw(), handle, linear.as_ptr(), angular.as_ptr()) }
    }

    pub fn shift_body(&mut self, handle: i32, by: [f32; 3]) {
        // SAFETY: a live body handle and one triple.
        unsafe { ffi::vp_shift_body(self.raw(), handle, by.as_ptr()) }
    }

    pub fn shift(&mut self, by: [f32; 3]) {
        // SAFETY: three floats.
        unsafe { ffi::vp_shift(self.raw(), by.as_ptr()) }
    }

    pub fn add_character(&mut self, key: u64, character: &ffi::Character, position: [f32; 3]) -> Option<i32> {
        // SAFETY: three floats; the shim copies the description.
        let handle = unsafe { ffi::vp_add_character(self.raw(), key, character, position.as_ptr()) };
        (handle >= 0).then_some(handle)
    }

    pub fn remove_character(&mut self, handle: i32) {
        // SAFETY: a live character handle.
        unsafe { ffi::vp_remove_character(self.raw(), handle) }
    }

    pub fn place_character(&mut self, handle: i32, position: [f32; 3]) {
        // SAFETY: a live character handle; three floats.
        unsafe { ffi::vp_place_character(self.raw(), handle, position.as_ptr()) }
    }

    pub fn move_character(&mut self, handle: i32, displacement: [f32; 3], seconds: f32) -> ffi::Moved {
        let mut out = ffi::Moved::default();
        // SAFETY: a live character handle; three floats in, one result out.
        unsafe { ffi::vp_move_character(self.raw(), handle, displacement.as_ptr(), seconds, &raw mut out) };
        out
    }
}

impl Drop for Scene {
    fn drop(&mut self) {
        // SAFETY: made by `vp_create` and released once; no step is running.
        unsafe { ffi::vp_release(self.raw()) }
    }
}
