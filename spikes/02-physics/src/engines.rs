//! The same scene description, driven through three engines.

use rapier3d::math::Vector;
use rapier3d::prelude::*;
use std::ffi::c_void;

pub const DT: f32 = 1.0 / 60.0;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct BodyDesc {
    pub shape: i32,  // 0 box, 1 sphere, 2 capsule
    pub motion: i32, // 0 static, 1 kinematic, 2 dynamic
    pub half: [f32; 3],
    pub pos: [f32; 3],
    pub vel: [f32; 3],
    pub angvel: [f32; 3],
    pub pinned: i32,
    pub pin: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Params {
    pub gravity: [f32; 3],
    pub friction: f32,
    pub restitution: f32,
    pub gyro: i32,
}

impl Default for Params {
    fn default() -> Self {
        Params { gravity: [0.0, -9.81, 0.0], friction: 0.5, restitution: 0.0, gyro: 0 }
    }
}

unsafe extern "C" {
    fn jolt_create(b: *const BodyDesc, n: i32, p: *const Params, threads: i32) -> *mut c_void;
    fn jolt_step(w: *mut c_void, dt: f32);
    fn jolt_state(w: *mut c_void, out: *mut f32);
    fn jolt_set_velocity(w: *mut c_void, body: i32, x: f32, y: f32, z: f32);
    fn jolt_save(w: *mut c_void, out: *mut u8, cap: i32) -> i32;
    fn jolt_restore(w: *mut c_void, data: *const u8, size: i32) -> i32;
    fn jolt_errors(w: *mut c_void) -> i32;
    fn jolt_destroy(w: *mut c_void);
    fn b3s_create(b: *const BodyDesc, n: i32, p: *const Params, threads: i32) -> *mut c_void;
    fn b3s_step(w: *mut c_void, dt: f32);
    fn b3s_state(w: *mut c_void, out: *mut f32);
    fn b3s_set_velocity(w: *mut c_void, body: i32, x: f32, y: f32, z: f32);
    fn b3s_save(w: *mut c_void, out: *mut u8, cap: i32) -> i32;
    fn b3s_restore(data: *const u8, size: i32, original: *const c_void, threads: i32) -> *mut c_void;
    fn b3s_destroy(w: *mut c_void);
    fn jolt_weld(w: *mut c_void, a: i32, b: i32);
    fn jolt_break_welds(w: *mut c_void, max_force: f32, dt: f32) -> i32;
    fn jolt_add_cloth(w: *mut c_void, n: i32, spacing: f32, height: f32) -> i32;
    fn jolt_cloth_state(w: *mut c_void, out: *mut f32);
    fn b3s_weld(w: *mut c_void, a: i32, b: i32);
    fn b3s_break_welds(w: *mut c_void, max_force: f32) -> i32;
    fn b3s_wind(w: *mut c_void, body: i32);
}

pub trait Engine: Send {
    fn step(&mut self);
    /// 13 floats per body, in creation order.
    fn state(&mut self, out: &mut [f32]);
    fn set_velocity(&mut self, body: usize, v: [f32; 3]);
    fn snapshot(&mut self) -> Vec<u8>;
    /// Non-zero if the engine dropped work (full contact buffers, for example).
    fn errors(&mut self) -> i32 {
        0
    }
    /// Join two bodies rigidly at their midpoint.
    fn weld(&mut self, a: usize, b: usize);
    /// Remove welds carrying more than `max_force` newtons; returns how many.
    fn break_welds(&mut self, max_force: f32) -> usize;
    /// An n*n cloth with pinned corners. False if the engine has no cloth.
    fn add_cloth(&mut self, _n: usize, _spacing: f32, _height: f32) -> bool {
        false
    }
    fn cloth_positions(&mut self) -> Vec<[f32; 3]> {
        Vec::new()
    }
    /// Apply built-in aerodynamic drag for one step. False if there is none.
    fn drag(&mut self, _body: usize) -> bool {
        false
    }
}

// ---- Rapier ----

pub struct Rapier {
    world: PhysicsWorld,
    bodies: Vec<RigidBodyHandle>,
    welds: Vec<Option<ImpulseJointHandle>>,
    cloth: Option<SoftBodyHandle>,
}

fn v3(a: [f32; 3]) -> Vector {
    Vector::new(a[0], a[1], a[2])
}

impl Rapier {
    pub fn new(descs: &[BodyDesc], p: &Params, threads: usize) -> Self {
        let mut world = PhysicsWorld::new();
        world.gravity = v3(p.gravity);
        world.integration_parameters.dt = DT;
        // Solver knobs for the accuracy-versus-cost test; Rapier's defaults when unset.
        let knob = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<usize>().ok());
        if let Some(v) = knob("RAPIER_ITERS") { world.integration_parameters.num_solver_iterations = v; }
        if let Some(v) = knob("RAPIER_PGS") { world.integration_parameters.num_internal_pgs_iterations = v; }
        if let Some(v) = knob("RAPIER_HZ") { world.integration_parameters.contact_softness.natural_frequency = v as f32; }
        world.configure_thread_pool(threads).unwrap();
        let mut bodies = Vec::new();
        for d in descs {
            let builder = match d.motion {
                0 => RigidBodyBuilder::fixed(),
                1 => RigidBodyBuilder::kinematic_velocity_based(),
                _ => RigidBodyBuilder::dynamic(),
            };
            let body = world.insert_body(
                builder
                    .translation(v3(d.pos))
                    .linvel(v3(d.vel))
                    .angvel(v3(d.angvel))
                    .gyroscopic_forces_enabled(p.gyro != 0 || d.motion == 2)
                    .can_sleep(false),
            );
            let shape = match d.shape {
                0 => ColliderBuilder::cuboid(d.half[0], d.half[1], d.half[2]),
                1 => ColliderBuilder::ball(d.half[0]),
                _ => ColliderBuilder::capsule_y(d.half[1], d.half[0]),
            };
            world.insert_collider(
                shape.density(1000.0).friction(p.friction).restitution(p.restitution),
                Some(body),
            );
            if d.pinned != 0 {
                let anchor = world.insert_body(RigidBodyBuilder::fixed().translation(v3(d.pin)));
                let arm = [d.pin[0] - d.pos[0], d.pin[1] - d.pos[1], d.pin[2] - d.pos[2]];
                world.insert_impulse_joint(anchor, body, SphericalJointBuilder::new().local_anchor2(v3(arm)));
            }
            bodies.push(body);
        }
        Rapier { world, bodies, welds: Vec::new(), cloth: None }
    }

    /// Restore from a snapshot. The thread pool is not part of the state.
    pub fn restore(data: &[u8], bodies: &[RigidBodyHandle], threads: usize) -> Self {
        let mut world: PhysicsWorld = bincode::deserialize(data).expect("snapshot");
        world.configure_thread_pool(threads).unwrap();
        Rapier { world, bodies: bodies.to_vec(), welds: Vec::new(), cloth: None }
    }

    pub fn handles(&self) -> Vec<RigidBodyHandle> {
        self.bodies.clone()
    }
}

impl Engine for Rapier {
    fn step(&mut self) {
        self.world.step();
    }
    fn state(&mut self, out: &mut [f32]) {
        for (h, o) in self.bodies.iter().zip(out.chunks_exact_mut(13)) {
            let b = &self.world.bodies[*h];
            let (x, q, v, a) = (b.translation(), *b.rotation(), b.linvel(), b.angvel());
            o.copy_from_slice(&[x.x, x.y, x.z, q.x, q.y, q.z, q.w, v.x, v.y, v.z, a.x, a.y, a.z]);
        }
    }
    fn set_velocity(&mut self, body: usize, v: [f32; 3]) {
        self.world.bodies[self.bodies[body]].set_linvel(v3(v), true);
    }
    fn snapshot(&mut self) -> Vec<u8> {
        bincode::serialize(&self.world).expect("serialise")
    }
    fn weld(&mut self, a: usize, b: usize) {
        let (ha, hb) = (self.bodies[a], self.bodies[b]);
        let half = (self.world.bodies[hb].translation() - self.world.bodies[ha].translation()) * 0.5;
        let joint = FixedJointBuilder::new().local_anchor1(half).local_anchor2(-half);
        self.welds.push(Some(self.world.insert_impulse_joint(ha, hb, joint)));
    }
    fn break_welds(&mut self, max_force: f32) -> usize {
        let mut broken = 0;
        // Rapier's impulses are per substep, one substep per solver iteration.
        let substep = DT / self.world.integration_parameters.num_solver_iterations as f32;
        for w in &mut self.welds {
            let Some(h) = *w else { continue };
            let j = self.world.impulse_joints.get(h).unwrap().impulses;
            let force = (j[0] * j[0] + j[1] * j[1] + j[2] * j[2]).sqrt() / substep;
            if force > max_force {
                self.world.impulse_joints.remove(h, true);
                *w = None;
                broken += 1;
            }
        }
        broken
    }
    fn add_cloth(&mut self, n: usize, spacing: f32, height: f32) -> bool {
        let half = 0.5 * spacing * (n - 1) as f32;
        let last = (n - 1) as u32;
        let n32 = n as u32;
        let cloth = SoftBodyBuilder::cloth(
            Vector::new(-half, height, -half),
            Vector::new(spacing, 0.0, 0.0),
            Vector::new(0.0, 0.0, spacing),
            n,
            n,
        )
        .mass(10.0)
        .pinned_particles([0, last, last * n32, last * n32 + last]);
        self.cloth = Some(self.world.insert_soft_body(cloth));
        true
    }
    fn cloth_positions(&mut self) -> Vec<[f32; 3]> {
        let body = &self.world.soft_bodies[self.cloth.unwrap()];
        body.particle_positions().map(|p| [p.x, p.y, p.z]).collect()
    }
}

// ---- Jolt ----

pub struct Jolt {
    w: *mut c_void,
    n: usize,
    cloth: usize,
}
unsafe impl Send for Jolt {}

impl Jolt {
    pub fn new(descs: &[BodyDesc], p: &Params, threads: usize) -> Self {
        let w = unsafe { jolt_create(descs.as_ptr(), descs.len() as i32, p, threads as i32) };
        Jolt { w, n: descs.len(), cloth: 0 }
    }
    pub fn restore(&mut self, data: &[u8]) {
        assert_eq!(unsafe { jolt_restore(self.w, data.as_ptr(), data.len() as i32) }, 1);
    }
}

impl Engine for Jolt {
    fn step(&mut self) {
        unsafe { jolt_step(self.w, DT) }
    }
    fn state(&mut self, out: &mut [f32]) {
        assert!(out.len() >= self.n * 13);
        unsafe { jolt_state(self.w, out.as_mut_ptr()) }
    }
    fn set_velocity(&mut self, body: usize, v: [f32; 3]) {
        unsafe { jolt_set_velocity(self.w, body as i32, v[0], v[1], v[2]) }
    }
    fn snapshot(&mut self) -> Vec<u8> {
        unsafe {
            let n = jolt_save(self.w, std::ptr::null_mut(), 0);
            let mut data = vec![0u8; n as usize];
            jolt_save(self.w, data.as_mut_ptr(), n);
            data
        }
    }
    fn errors(&mut self) -> i32 {
        unsafe { jolt_errors(self.w) }
    }
    fn weld(&mut self, a: usize, b: usize) {
        unsafe { jolt_weld(self.w, a as i32, b as i32) }
    }
    fn break_welds(&mut self, max_force: f32) -> usize {
        unsafe { jolt_break_welds(self.w, max_force, DT) as usize }
    }
    fn add_cloth(&mut self, n: usize, spacing: f32, height: f32) -> bool {
        self.cloth = unsafe { jolt_add_cloth(self.w, n as i32, spacing, height) } as usize;
        true
    }
    fn cloth_positions(&mut self) -> Vec<[f32; 3]> {
        let mut out = vec![[0.0f32; 3]; self.cloth];
        unsafe { jolt_cloth_state(self.w, out.as_mut_ptr().cast()) }
        out
    }
}

impl Drop for Jolt {
    fn drop(&mut self) {
        unsafe { jolt_destroy(self.w) }
    }
}

// ---- Box3D ----

pub struct Box3d {
    w: *mut c_void,
    n: usize,
}
unsafe impl Send for Box3d {}

impl Box3d {
    pub fn new(descs: &[BodyDesc], p: &Params, threads: usize) -> Self {
        let w = unsafe { b3s_create(descs.as_ptr(), descs.len() as i32, p, threads as i32) };
        Box3d { w, n: descs.len() }
    }
    /// Creating Box3D worlds is not thread-safe: call this from one thread.
    pub fn restore(data: &[u8], original: &Box3d, threads: usize) -> Self {
        let w = unsafe { b3s_restore(data.as_ptr(), data.len() as i32, original.w, threads as i32) };
        assert!(!w.is_null(), "Box3D snapshot restore failed");
        Box3d { w, n: original.n }
    }
}

impl Engine for Box3d {
    fn step(&mut self) {
        unsafe { b3s_step(self.w, DT) }
    }
    fn state(&mut self, out: &mut [f32]) {
        assert!(out.len() >= self.n * 13);
        unsafe { b3s_state(self.w, out.as_mut_ptr()) }
    }
    fn set_velocity(&mut self, body: usize, v: [f32; 3]) {
        unsafe { b3s_set_velocity(self.w, body as i32, v[0], v[1], v[2]) }
    }
    fn snapshot(&mut self) -> Vec<u8> {
        unsafe {
            let n = b3s_save(self.w, std::ptr::null_mut(), 0);
            let mut data = vec![0u8; n as usize];
            b3s_save(self.w, data.as_mut_ptr(), n);
            data
        }
    }
    fn weld(&mut self, a: usize, b: usize) {
        unsafe { b3s_weld(self.w, a as i32, b as i32) }
    }
    fn break_welds(&mut self, max_force: f32) -> usize {
        unsafe { b3s_break_welds(self.w, max_force) as usize }
    }
    fn drag(&mut self, body: usize) -> bool {
        unsafe { b3s_wind(self.w, body as i32) }
        true
    }
}

impl Drop for Box3d {
    fn drop(&mut self) {
        unsafe { b3s_destroy(self.w) }
    }
}

// ---- PhysX (only when built with VALK_PHYSX) ----

#[cfg(physx)]
mod physx {
    use super::*;

    unsafe extern "C" {
        fn physx_create(b: *const BodyDesc, n: i32, p: *const Params, threads: i32) -> *mut c_void;
        fn physx_step(w: *mut c_void, dt: f32);
        fn physx_state(w: *mut c_void, out: *mut f32);
        fn physx_set_velocity(w: *mut c_void, body: i32, x: f32, y: f32, z: f32);
        fn physx_weld(w: *mut c_void, a: i32, b: i32);
        fn physx_break_welds(w: *mut c_void, max_force: f32) -> i32;
        fn physx_errors(w: *mut c_void) -> i32;
        fn physx_destroy(w: *mut c_void);
        fn physx_save(w: *mut c_void, out: *mut u8, cap: i32) -> i32;
        fn physx_restore(w: *mut c_void, data: *const u8);
    }

    pub struct PhysX {
        w: *mut c_void,
        n: usize,
    }
    unsafe impl Send for PhysX {}

    impl PhysX {
        pub fn new(descs: &[BodyDesc], p: &Params, threads: usize) -> Self {
            let w = unsafe { physx_create(descs.as_ptr(), descs.len() as i32, p, threads as i32) };
            PhysX { w, n: descs.len() }
        }
        /// Put saved poses and velocities back; see physx_save for what is missing.
        pub fn restore(&mut self, data: &[u8]) {
            assert_eq!(data.len(), self.n * 13 * 4);
            unsafe { physx_restore(self.w, data.as_ptr()) }
        }
    }

    impl Engine for PhysX {
        fn step(&mut self) {
            unsafe { physx_step(self.w, DT) }
        }
        fn state(&mut self, out: &mut [f32]) {
            assert!(out.len() >= self.n * 13);
            unsafe { physx_state(self.w, out.as_mut_ptr()) }
        }
        fn set_velocity(&mut self, body: usize, v: [f32; 3]) {
            unsafe { physx_set_velocity(self.w, body as i32, v[0], v[1], v[2]) }
        }
        fn snapshot(&mut self) -> Vec<u8> {
            unsafe {
                let n = physx_save(self.w, std::ptr::null_mut(), 0);
                let mut data = vec![0u8; n as usize];
                physx_save(self.w, data.as_mut_ptr(), n);
                data
            }
        }
        fn errors(&mut self) -> i32 {
            unsafe { physx_errors(self.w) }
        }
        fn weld(&mut self, a: usize, b: usize) {
            unsafe { physx_weld(self.w, a as i32, b as i32) }
        }
        fn break_welds(&mut self, max_force: f32) -> usize {
            unsafe { physx_break_welds(self.w, max_force) as usize }
        }
    }

    impl Drop for PhysX {
        fn drop(&mut self) {
            unsafe { physx_destroy(self.w) }
        }
    }
}

#[cfg(physx)]
pub use physx::PhysX;

pub fn create(name: &str, descs: &[BodyDesc], p: &Params, threads: usize) -> Box<dyn Engine> {
    match name {
        #[cfg(physx)]
        "physx" => Box::new(physx::PhysX::new(descs, p, threads)),
        "rapier" => Box::new(Rapier::new(descs, p, threads)),
        "jolt" => Box::new(Jolt::new(descs, p, threads)),
        "box3d" => Box::new(Box3d::new(descs, p, threads)),
        _ => panic!("unknown engine {name}"),
    }
}
