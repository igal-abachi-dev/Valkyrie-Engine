//! The lived-in building of spike 13 as engine data: four storeys of welded columns, slabs and
//! walls, rooms with furniture, people as ragdolls, and a truck that drives into it. The test and
//! the timing example share it.

#![allow(dead_code)]

use std::sync::Arc;
use valkyrie_core::{Result, StableId};
use valkyrie_ecs::{Entity, Schedule, World};
use valkyrie_engine::{Engine, Game, Settings};
use valkyrie_physics::breakable::{Breakable, Piece};
use valkyrie_physics::{
    BallJoint, BoxShape, CapsuleShape, Joint, Ragdoll, RigidBody, SphereShape, Surface, Velocity, breakable,
};
use valkyrie_scene::Transform;

/// The force at which a weld of the spike broke.
const WELD: f32 = 200_000.0;

/// What drives into the building.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Vehicle {
    None,
    Car,
    Truck,
}

struct Town(Vehicle);

impl Game for Town {
    fn name(&self) -> &str {
        "town"
    }
    fn register(&self, world: &mut World) -> Result<()> {
        breakable::register(world)?;
        build(world, self.0)
    }
    fn systems(&self, schedule: &mut Schedule) {
        valkyrie_physics::add_systems(schedule);
        breakable::add_systems(schedule);
    }
}

pub fn town(threads: usize, vehicle: Vehicle) -> Engine {
    let settings = Settings { threads, ..Settings::default() };
    Engine::start(settings, Arc::new(Town(vehicle))).expect("the town starts")
}

fn at(x: f32, y: f32, z: f32) -> Transform {
    Transform { position: [f64::from(x), f64::from(y), f64::from(z)], ..Transform::default() }
}

fn held() -> RigidBody {
    RigidBody { kinematic: true, ..RigidBody::default() }
}

fn surface() -> Surface {
    Surface { friction: 0.5, restitution: 0.0 }
}

struct Builder<'a> {
    world: &'a mut World,
    of: StableId,
}

impl Builder<'_> {
    fn part(&mut self, centre: [f32; 3], half: [f32; 3]) -> Result<Entity> {
        let shape = BoxShape { half, ..BoxShape::default() };
        self.world.spawn((Piece { of: self.of }, at(centre[0], centre[1], centre[2]), shape, held(), surface()))
    }

    fn joint(&mut self, first: Entity, second: Entity, meet: [f32; 3], strength: f32) -> Result<Entity> {
        let place = |e: Entity| self.world.get::<Transform>(e).expect("placed").position;
        let (a, b) = (place(first), place(second));
        let joint = Joint {
            first: self.world.id(first).expect("alive"),
            second: self.world.id(second).expect("alive"),
            anchor_first: std::array::from_fn(|i| (f64::from(meet[i]) - a[i]) as f32),
            anchor_second: std::array::from_fn(|i| f64::from(meet[i]) - b[i]),
            break_force: strength,
            ..Joint::default()
        };
        self.world.spawn((joint,))
    }

    fn weld(&mut self, first: Entity, second: Entity) -> Result<()> {
        let place = |e: Entity| self.world.get::<Transform>(e).expect("placed").position;
        let (a, b) = (place(first), place(second));
        let meet: [f32; 3] = std::array::from_fn(|i| ((a[i] + b[i]) / 2.0) as f32);
        self.joint(first, second, meet, WELD).map(drop)
    }

    /// A torso, head, two legs and two arms, standing on `floor`.
    fn person(&mut self, x: f32, floor: f32, z: f32) -> Result<()> {
        let torso = self.part([x, floor + 1.125, z], [0.17, 0.29, 0.11])?;
        let head = SphereShape { radius: 0.12, ..SphereShape::default() };
        let head = self.world.spawn((Piece { of: self.of }, at(x, floor + 1.545, z), head, held(), surface()))?;
        let mut links = vec![(head, [x, floor + 1.42, z])];
        for side in [-1.0f32, 1.0] {
            for (radius, half_height, across, height, joint_across, joint_height) in
                [(0.08, 0.33, 0.1, 0.415, 0.1, 0.83), (0.05, 0.26, 0.23, 1.08, 0.2, 1.36)]
            {
                let shape = CapsuleShape { radius, half_height, ..CapsuleShape::default() };
                let place = at(x + side * across, floor + height, z);
                let limb = self.world.spawn((Piece { of: self.of }, place, shape, held(), surface()))?;
                links.push((limb, [x + side * joint_across, floor + joint_height, z]));
            }
        }
        for (piece, meet) in links {
            let joint = self.joint(piece, torso, meet, 0.0)?;
            self.world.insert(joint, BallJoint::default())?;
            self.world.insert(joint, Ragdoll)?;
        }
        Ok(())
    }
}

pub fn build(world: &mut World, vehicle: Vehicle) -> Result<()> {
    let ground = BoxShape { half: [80.0, 1.0, 80.0], ..BoxShape::default() };
    let ground = world.spawn((at(0.0, -1.0, 0.0), ground, surface()))?;
    let whole = world.spawn((Breakable::default(),))?;
    let of = world.id(whole).expect("alive");
    let mut b = Builder { world, of };

    let mut slab_below = [[ground; 3]; 4];
    for storey in 0..4 {
        let y = 3.2 * storey as f32;
        let mut column = Vec::new();
        for i in 0..5 {
            let mut row = Vec::new();
            for j in 0..4 {
                row.push(b.part([-8.0 + 4.0 * i as f32, y + 1.474, -6.0 + 4.0 * j as f32], [0.175, 1.473, 0.175])?);
            }
            column.push(row);
        }
        let mut slab = Vec::new();
        for i in 0..4 {
            let mut row = Vec::new();
            for j in 0..3 {
                row.push(b.part([-6.0 + 4.0 * i as f32, y + 3.075, -4.0 + 4.0 * j as f32], [1.995, 0.124, 1.995])?);
            }
            slab.push(row);
        }
        for i in 0..4 {
            for j in 0..3 {
                for (di, dj) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                    b.weld(column[i + di][j + dj], slab[i][j])?;
                    b.weld(column[i + di][j + dj], slab_below[i][j])?;
                }
            }
        }
        for i in 0..4 {
            for j in 0..3 {
                if i < 3 {
                    b.weld(slab[i][j], slab[i + 1][j])?;
                }
                if j < 2 {
                    b.weld(slab[i][j], slab[i][j + 1])?;
                }
            }
        }

        // Outer walls: in each bay a pier, a window with sill and lintel, a pier.
        let mut outer =
            |along_x: bool, start: f32, line: f32, columns: [Entity; 2], below: Entity, above: Entity| -> Result<()> {
                let mut piece = |centre: f32, half: f32, cy: f32, hy: f32| {
                    if along_x {
                        b.part([start + centre, y + cy, line], [half, hy, 0.1])
                    } else {
                        b.part([line, y + cy, start + centre], [0.1, hy, half])
                    }
                };
                let left = piece(0.63, 0.448, 1.474, 1.472)?;
                let right = piece(3.37, 0.448, 1.474, 1.472)?;
                let sill = piece(2.0, 0.918, 0.451, 0.449)?;
                let lintel = piece(2.0, 0.918, 2.647, 0.299)?;
                for wall in [left, right, sill] {
                    b.weld(wall, below)?;
                }
                b.weld(left, columns[0])?;
                b.weld(right, columns[1])?;
                for (first, second) in [
                    (left, above),
                    (right, above),
                    (sill, left),
                    (sill, right),
                    (lintel, left),
                    (lintel, right),
                    (lintel, above),
                ] {
                    b.weld(first, second)?;
                }
                Ok(())
            };
        for i in 0..4 {
            let start = -8.0 + 4.0 * i as f32;
            outer(true, start, 6.0, [column[i][3], column[i + 1][3]], slab_below[i][2], slab[i][2])?;
            outer(true, start, -6.0, [column[i][0], column[i + 1][0]], slab_below[i][0], slab[i][0])?;
        }
        for j in 0..3 {
            let start = -6.0 + 4.0 * j as f32;
            outer(false, start, -8.0, [column[0][j], column[0][j + 1]], slab_below[0][j], slab[0][j])?;
            outer(false, start, 8.0, [column[4][j], column[4][j + 1]], slab_below[3][j], slab[3][j])?;
        }

        // Corridor walls with a door in each bay.
        for i in 0..4 {
            for (z, c) in [(-2.0f32, 1), (2.0, 2)] {
                let x = -8.0 + 4.0 * i as f32;
                let wide = b.part([x + 0.93, y + 1.474, z], [0.748, 1.472, 0.05])?;
                let narrow = b.part([x + 3.25, y + 1.474, z], [0.568, 1.472, 0.05])?;
                b.weld(wide, column[i][c])?;
                b.weld(narrow, column[i + 1][c])?;
                for id in [wide, narrow] {
                    b.weld(id, slab_below[i][1])?;
                    b.weld(id, slab[i][1])?;
                }
            }
        }

        // Rooms: offices on the lower two floors, homes above.
        for i in 0..4 {
            for s in [-1.0f32, 1.0] {
                let (cx, cz) = (-6.0 + 4.0 * i as f32, 4.0 * s);
                let mut put = |dx: f32, dz: f32, half: [f32; 3]| {
                    b.part([cx + dx, y + half[1] + 0.001, cz + s * dz], half).map(drop)
                };
                put(1.7, 0.0, [0.17, 0.9, 0.5])?; // shelf
                if storey < 2 {
                    for dx in [-0.8, 0.8] {
                        put(dx, 0.5, [0.68, 0.375, 0.35])?; // desk
                        put(dx, -0.25, [0.25, 0.25, 0.25])?; // chair
                    }
                    for dx in [-0.8, 0.8] {
                        b.person(cx + dx, y, cz + s * -1.2)?;
                    }
                } else {
                    put(-0.8, 0.9, [1.0, 0.25, 0.75])?; // bed
                    put(-0.8, -1.35, [0.9, 0.4, 0.4])?; // sofa
                    put(0.7, -0.2, [0.6, 0.375, 0.4])?; // table
                    put(0.7, -0.9, [0.23, 0.25, 0.23])?;
                    put(0.7, 0.5, [0.23, 0.25, 0.23])?;
                    b.person(cx - 0.5, y, cz + s * -0.4)?;
                    b.person(cx + 0.7, y, cz + s * 1.3)?;
                }
            }
        }
        b.person(-3.0, y, 0.0)?;
        b.person(3.0, y, 0.5)?;

        for i in 0..4 {
            for j in 0..3 {
                slab_below[i][j] = slab[i][j];
            }
        }
    }

    // A 2.4 t car-sized block, or a 16 t truck-sized one, 4.7 m short of the wall, at 60 km/h.
    let (place, half, mass) = match vehicle {
        Vehicle::None => return Ok(()),
        Vehicle::Car => (at(-2.0, 0.46, 12.0), [0.6, 0.45, 1.1], 2400.0),
        Vehicle::Truck => (at(-2.0, 0.91, 12.9), [1.1, 0.9, 2.0], 16_000.0),
    };
    let body = RigidBody { mass, ..RigidBody::default() };
    let velocity = Velocity { linear: [0.0, 0.0, -16.7], ..Velocity::default() };
    world.spawn((place, BoxShape { half, ..BoxShape::default() }, body, surface(), velocity)).map(drop)
}

/// Welds (joints that can break) that have broken.
pub fn broken_welds(e: &Engine) -> usize {
    joints(e).filter(|j| j.break_force > 0.0 && j.broken).count()
}

pub fn welds(e: &Engine) -> usize {
    joints(e).filter(|j| j.break_force > 0.0).count()
}

fn joints(e: &Engine) -> impl Iterator<Item = Joint> + '_ {
    let world = e.world();
    world.ids().filter_map(move |i| world.get::<Joint>(world.entity(i)?).copied())
}

/// How far apart the two sides of the worst ragdoll joint are, in m.
pub fn stretch(e: &Engine) -> f64 {
    let world = e.world();
    let side = |id: StableId, anchor: [f32; 3]| -> Option<[f64; 3]> {
        let at = world.get::<Transform>(world.entity(id)?)?;
        let turned = (valkyrie_core::Quat::from_array(at.rotation) * valkyrie_core::Vec3::from(anchor)).to_array();
        Some(std::array::from_fn(|i| at.position[i] + f64::from(turned[i])))
    };
    let mut worst = 0.0f64;
    for i in world.ids() {
        let Some(entity) = world.entity(i) else { continue };
        if world.get::<Ragdoll>(entity).is_none() {
            continue;
        }
        let Some(joint) = world.get::<Joint>(entity) else { continue };
        let a = side(joint.first, joint.anchor_first);
        let b = side(joint.second, joint.anchor_second.map(|x| x as f32));
        if let (Some(a), Some(b)) = (a, b) {
            worst = worst.max((0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>().sqrt());
        }
    }
    worst
}

/// Ragdoll joints whose piece has been let go.
pub fn loose_limbs(e: &Engine) -> usize {
    let world = e.world();
    (world.ids())
        .filter(|&i| {
            let Some(entity) = world.entity(i) else { return false };
            let Some(joint) = world.get::<Joint>(entity).filter(|_| world.get::<Ragdoll>(entity).is_some()) else {
                return false;
            };
            world.entity(joint.first).and_then(|p| world.get::<RigidBody>(p)).is_some_and(|b| !b.kinematic)
        })
        .count()
}

/// Pieces that are loose, and all pieces.
pub fn loose(e: &Engine) -> (usize, usize) {
    let world = e.world();
    let pieces: Vec<bool> = (world.ids())
        .filter_map(|i| {
            let entity = world.entity(i)?;
            world.get::<Piece>(entity)?;
            Some(!world.get::<RigidBody>(entity)?.kinematic)
        })
        .collect();
    (pieces.iter().filter(|l| **l).count(), pieces.len())
}
