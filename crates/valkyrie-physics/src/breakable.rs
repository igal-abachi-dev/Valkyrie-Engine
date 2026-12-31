//! Buildings that break. A building's pieces are cut beforehand and welded together with joints
//! that have a breaking force. They are held still, as kinematic bodies that cost next to
//! nothing, until something is about to hit them; then the ones around the hit are let go.
//!
//! A held piece also falls when nothing carries it any more. What carries a piece: the fixed
//! world (a shape without a `RigidBody`, or a joint to the world), a chain of unbroken joints
//! that leads there, or, for a piece that is not welded, a held piece or fixed thing under it.
//! A `Trigger` is not solid and carries nothing. A piece placed relative to a parent stays so
//! while it is held, and is placed in the world when it breaks off.
//!
//! A game that has such buildings adds this module's systems beside the physics ones.

use crate::components::{BoxShape, CapsuleShape, HullShape, Impulse, RigidBody, SphereShape, Trigger, Velocity};
use crate::events::JointBroke;
use crate::joints::{Joint, Ragdoll};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use valkyrie_core::{Hasher64, Quat, Result, StableId, Vec3};
use valkyrie_ecs::{Component, Events, Resource, Schedule, With, Without, World};
use valkyrie_engine::{InStage, Stage};
use valkyrie_scene::{GlobalTransform, Parent, Transform};

/// Something that breaks into its [`Piece`]s, such as a building or a wall.
///
/// ```
/// use valkyrie_ecs::World;
/// use valkyrie_physics::{BoxShape, RigidBody, breakable};
/// use valkyrie_scene::Transform;
///
/// let mut world = World::new(0);
/// breakable::register(&mut world)?;
/// let wall = world.spawn((breakable::Breakable::default(),))?;
/// let of = world.id(wall).expect("alive");
/// let held = RigidBody { kinematic: true, ..RigidBody::default() };
/// world.spawn((breakable::Piece { of }, held, BoxShape::default(), Transform::default()))?;
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct Breakable {
    /// Momentum (mass times speed) that a moving body needs for pieces in its way to be let go.
    /// Anything slower than 0.5 m/s lets nothing go.
    #[field(units = "N*s", min = 0.0)]
    pub momentum: f32,
    /// Held pieces this near to where something from outside hits are let go with it.
    #[field(units = "m", min = 0.0)]
    pub radius: f32,
    /// The most loose pieces at once; beyond it the smallest are removed. 0 sets no limit.
    #[field(units = "1")]
    pub most_loose: u32,
}

impl Default for Breakable {
    fn default() -> Self {
        Breakable { momentum: 500.0, radius: 6.0, most_loose: 0 }
    }
}

/// A piece of a [`Breakable`]. It is held while its `RigidBody` is kinematic, and loose after.
#[derive(Component, Clone, Copy, Default, PartialEq, Debug)]
pub struct Piece {
    /// The `Breakable` it belongs to.
    pub of: StableId,
}

/// What could carry a piece at the last look: a number for each fixed shape, piece and unbroken
/// joint, sorted. It is kept in the World, so that a forked or rebuilt run notices the same
/// losses as the run it came from.
#[derive(Clone, Default)]
struct Carriers {
    /// The sum of the numbers, which tells cheaply that nothing has changed. None before the
    /// first look.
    sum: Option<u64>,
    items: Arc<Vec<u64>>,
}

impl Resource for Carriers {
    const NAME: &'static str = "BreakableCarriers";

    fn hash(&self, hasher: &mut Hasher64) {
        if let Some(sum) = self.sum {
            hasher.write_u64(sum);
        }
    }
}

/// Registers the components of this module and of physics.
///
/// ```
/// use valkyrie_ecs::World;
///
/// let mut world = World::new(0);
/// valkyrie_physics::breakable::register(&mut world)?;
/// assert!(world.registry().named("Breakable").is_ok());
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub fn register(world: &mut World) -> Result<()> {
    crate::register(world)?;
    world.register::<Breakable>()?;
    world.register::<Piece>()?;
    world.insert_resource(Carriers::default());
    Ok(())
}

/// Adds the two systems: before the physics step, what is about to be hit is let go; after it,
/// what lost its support in the step falls.
///
/// ```
/// use valkyrie_ecs::Schedule;
///
/// let mut schedule = Schedule::new();
/// valkyrie_physics::breakable::add_systems(&mut schedule);
/// ```
pub fn add_systems(schedule: &mut Schedule) {
    schedule.add_exclusive("physics.breakable_hits", hits).in_stage(Stage::PrePhysics);
    schedule.add_exclusive("physics.breakable_support", after_breaks).in_stage(Stage::PostPhysics);
}

/// How far ahead, in ticks, a moving body is looked at: far enough that what it hits is free
/// before they touch.
const AHEAD: f32 = 3.0;
/// A body slower than this lets nothing go, in m/s.
const SLOWEST: f32 = 0.5;
/// How far apart a piece may be from what it rests on, in m.
const RESTING: f32 = 0.05;

/// A shape as a box that is turned with its body.
#[derive(Clone, Copy)]
struct Solid {
    centre: [f64; 3],
    turn: Quat,
    half: Vec3,
}

impl Solid {
    fn offset(&self, point: [f64; 3]) -> Vec3 {
        let d: [f32; 3] = std::array::from_fn(|i| (point[i] - self.centre[i]) as f32);
        self.turn.conjugate() * Vec3::from(d)
    }

    /// From a point to the nearest point of the box.
    fn distance(&self, point: [f64; 3]) -> f32 {
        let at = self.offset(point);
        (at - at.clamp(-self.half, self.half)).length()
    }

    /// How far it reaches along each axis of the world.
    fn reach(&self) -> Vec3 {
        let along = |axis: Vec3, size: f32| (self.turn * axis).abs() * size;
        along(Vec3::X, self.half.x) + along(Vec3::Y, self.half.y) + along(Vec3::Z, self.half.z)
    }

    /// Whether this one stands on `under`: its underside is level with the other's top and they
    /// overlap seen from above.
    fn stands_on(&self, under: &Solid) -> bool {
        let (mine, theirs) = (self.reach(), under.reach());
        let apart = |i: usize| (self.centre[i] - under.centre[i]) as f32;
        let bottom = apart(1) - mine.y;
        (bottom - theirs.y).abs() <= RESTING && apart(0).abs() < mine.x + theirs.x && apart(2).abs() < mine.z + theirs.z
    }
}

/// Every solid shape that can be hit or stood on, by entity. Meshes and height fields reach too far to
/// be boxes; a piece joins them with a joint to the world.
fn solids(world: &mut World) -> Result<BTreeMap<StableId, Solid>> {
    let mut out = BTreeMap::new();
    macro_rules! gather {
        ($shape:ty, $half:expr) => {{
            let mut found: Vec<(StableId, Transform, $shape)> = Vec::new();
            world.query_filtered::<(StableId, &Transform, &$shape), Without<Trigger>>()?.for_each_page(
                |(ids, at, shapes)| {
                    found.extend(ids.iter().zip(at.iter().zip(shapes)).map(|(&id, (t, s))| (id, *t, *s)));
                },
            );
            // What has a parent is where the hierarchy puts it, not where its own numbers say.
            let mut placed: BTreeMap<StableId, GlobalTransform> = BTreeMap::new();
            world
                .query_filtered::<(StableId, &GlobalTransform), (With<Parent>, With<$shape>)>()?
                .for_each_page(|(ids, at)| placed.extend(ids.iter().copied().zip(at.iter().copied())));
            for (id, at, _) in &mut found {
                if let Some(g) = placed.get(id) {
                    (at.position, at.rotation, at.scale) = (g.position, g.rotation, g.scale);
                }
            }
            let stores = world.stores();
            for (id, at, shape) in found {
                let (offset, half): ([f32; 3], [f32; 3]) = $half(&shape, stores);
                let scale = Vec3::from(at.scale).abs();
                let turn = Quat::from_array(at.rotation);
                let moved = (turn * (Vec3::from(offset) * scale)).to_array();
                let centre = std::array::from_fn(|i| at.position[i] + f64::from(moved[i]));
                out.insert(id, Solid { centre, turn, half: Vec3::from(half) * scale });
            }
        }};
    }
    gather!(BoxShape, |b: &BoxShape, _| (b.offset, b.half));
    gather!(SphereShape, |s: &SphereShape, _| (s.offset, [s.radius; 3]));
    gather!(CapsuleShape, |c: &CapsuleShape, _| (c.offset, [c.radius, c.half_height + c.radius, c.radius]));
    gather!(HullShape, |h: &HullShape, stores: &valkyrie_ecs::Stores| {
        let points = stores.list(h.points).unwrap_or_default();
        let (mut low, mut high) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for &p in points {
            (low, high) = (low.min(p.into()), high.max(p.into()));
        }
        if points.is_empty() {
            return ([0.0; 3], [0.0; 3]);
        }
        (((low + high) * 0.5).to_array(), ((high - low) * 0.5).to_array())
    });
    Ok(out)
}

/// The pieces, the joints between them and which shapes are fixed, as the tick found them.
struct Scene {
    solids: BTreeMap<StableId, Solid>,
    bodies: BTreeMap<StableId, RigidBody>,
    /// Piece to the thing it is a piece of.
    pieces: BTreeMap<StableId, StableId>,
    /// Unbroken joints: entity, both ends (the second none for the world), and whether a ragdoll's.
    joints: Vec<(StableId, StableId, StableId, bool)>,
}

impl Scene {
    fn read(world: &mut World) -> Result<Self> {
        let mut scene =
            Scene { solids: solids(world)?, bodies: BTreeMap::new(), pieces: BTreeMap::new(), joints: Vec::new() };
        world.query::<(StableId, &RigidBody)>()?.for_each_page(|(ids, bodies)| {
            scene.bodies.extend(ids.iter().copied().zip(bodies.iter().copied()));
        });
        world.query::<(StableId, &Piece)>()?.for_each_page(|(ids, pieces)| {
            scene.pieces.extend(ids.iter().copied().zip(pieces.iter().map(|p| p.of)));
        });
        world.query::<(StableId, &Joint, Option<&Ragdoll>)>()?.for_each_page(|(ids, joints, ragdolls)| {
            for (&id, joint) in ids.iter().zip(joints).filter(|j| !j.1.broken) {
                scene.joints.push((id, joint.first, joint.second, ragdolls.is_some()));
            }
        });
        scene.joints.sort_unstable_by_key(|j| j.0);
        Ok(scene)
    }

    fn held(&self, id: StableId) -> bool {
        self.bodies.get(&id).is_some_and(|b| b.kinematic)
    }

    /// Lets the held pieces in `free` go, along with every piece that a ragdoll ties to one.
    fn release(&mut self, world: &mut World, mut free: BTreeSet<StableId>) -> bool {
        loop {
            let more: Vec<StableId> = (self.joints.iter().filter(|j| j.3))
                .flat_map(|&(_, a, b, _)| [(a, b), (b, a)])
                .filter(|(a, b)| free.contains(a) && !free.contains(b) && self.held(*b))
                .map(|(_, b)| b)
                .collect();
            if more.is_empty() {
                break;
            }
            free.extend(more);
        }
        let mut any = false;
        for id in free {
            let Some(body) = self.bodies.get_mut(&id).filter(|b| b.kinematic) else { continue };
            body.kinematic = false;
            let Some(entity) = world.entity(id) else { continue };
            // A moving body cannot have a parent: it goes on by itself from where it is.
            if world.get::<Parent>(entity).is_some()
                && let Some(&placed) = world.get::<GlobalTransform>(entity)
            {
                if let Some(at) = world.get_mut::<Transform>(entity) {
                    (at.position, at.rotation, at.scale) = (placed.position, placed.rotation, placed.scale);
                }
                world.remove::<Parent>(entity);
            }
            if let Some(mine) = world.get_mut::<RigidBody>(entity) {
                mine.kinematic = false;
                any = true;
            }
        }
        any
    }

    /// Lets go what nothing carries any more, among the pieces of `of`.
    fn drop_unsupported(&mut self, world: &mut World, of: &BTreeSet<StableId>) {
        let mine: Vec<StableId> = self.pieces.iter().filter(|p| of.contains(p.1)).map(|p| *p.0).collect();
        let fixed = |id: &StableId| !self.bodies.contains_key(id) && self.solids.contains_key(id);
        let welded: BTreeSet<StableId> = self.joints.iter().filter(|j| !j.3).flat_map(|j| [j.1, j.2]).collect();
        // Who hands support to whom.
        let mut carries: BTreeMap<StableId, Vec<StableId>> = BTreeMap::new();
        let mut carried: BTreeSet<StableId> = BTreeSet::new();
        for &(_, a, b, _) in &self.joints {
            if b.is_none() || fixed(&b) {
                carried.insert(a);
            } else if fixed(&a) {
                carried.insert(b);
            } else {
                carries.entry(a).or_default().push(b);
                carries.entry(b).or_default().push(a);
            }
        }
        // Every shape by how high its top is, so that only what is level with a piece's underside
        // is looked at.
        let mut tops: Vec<(f64, StableId)> =
            self.solids.iter().map(|(&id, s)| (s.centre[1] + f64::from(s.reach().y), id)).collect();
        tops.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        for &id in mine.iter().filter(|id| !welded.contains(id)) {
            let Some(solid) = self.solids.get(&id) else { continue };
            let bottom = solid.centre[1] - f64::from(solid.reach().y);
            let from = tops.partition_point(|t| t.0 < bottom - f64::from(RESTING));
            for &(_, under) in tops[from..].iter().take_while(|t| t.0 <= bottom + f64::from(RESTING)) {
                let other = &self.solids[&under];
                if under == id || !solid.stands_on(other) {
                    continue;
                }
                if fixed(&under) {
                    carried.insert(id);
                } else if self.held(under) {
                    carries.entry(under).or_default().push(id);
                }
            }
        }
        let mut next: Vec<StableId> = carried.iter().copied().collect();
        while let Some(id) = next.pop() {
            for &other in carries.get(&id).map_or(&[][..], Vec::as_slice) {
                if carried.insert(other) {
                    next.push(other);
                }
            }
        }
        let falls = mine.into_iter().filter(|id| self.held(*id) && !carried.contains(id)).collect();
        self.release(world, falls);
    }

    /// Lets go what nothing carries and removes loose pieces beyond the limit, until neither
    /// changes anything: a removed piece may have carried another.
    fn settle(&mut self, world: &mut World, breakables: &BTreeMap<StableId, Breakable>) {
        let all = breakables.keys().copied().collect();
        loop {
            self.drop_unsupported(world, &all);
            if !self.limit(world, breakables) {
                break;
            }
        }
    }

    /// Removes the smallest loose pieces beyond the limit, and their joints. Says whether it
    /// removed any.
    fn limit(&mut self, world: &mut World, breakables: &BTreeMap<StableId, Breakable>) -> bool {
        let mut removed = false;
        for (&of, breakable) in breakables {
            let mut loose: Vec<(f32, StableId)> = (self.pieces.iter())
                .filter(|&(id, owner)| *owner == of && self.bodies.get(id).is_some_and(|b| !b.kinematic))
                .map(|(&id, _)| {
                    let half = self.solids.get(&id).map_or(Vec3::ZERO, |s| s.half);
                    (half.x * half.y * half.z, id)
                })
                .collect();
            let most = breakable.most_loose as usize;
            if most == 0 || loose.len() <= most {
                continue;
            }
            loose.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            let gone: BTreeSet<StableId> = loose[..loose.len() - most].iter().map(|l| l.1).collect();
            let joints: Vec<StableId> =
                self.joints.iter().filter(|j| gone.contains(&j.1) || gone.contains(&j.2)).map(|j| j.0).collect();
            for &id in gone.iter().chain(&joints) {
                if let Some(entity) = world.entity(id) {
                    world.despawn(entity);
                }
                self.pieces.remove(&id);
                self.bodies.remove(&id);
                self.solids.remove(&id);
                removed = true;
            }
            self.joints.retain(|j| !joints.contains(&j.0));
        }
        removed
    }
}

fn breakables(world: &mut World) -> Result<BTreeMap<StableId, Breakable>> {
    let mut out = BTreeMap::new();
    world.query::<(StableId, &Breakable)>()?.for_each_page(|(ids, found)| {
        out.extend(ids.iter().copied().zip(found.iter().copied()));
    });
    Ok(out)
}

/// Before the step: lets go what moving bodies are about to hit and what has been given a push.
fn hits(world: &mut World) -> Result<()> {
    let breakables = breakables(world)?;
    let Some(least) = breakables.values().map(|b| b.momentum).min_by(f32::total_cmp) else { return Ok(()) };

    let mut pushed: Vec<StableId> = Vec::new();
    world.query::<(StableId, &Impulse, &Piece)>()?.for_each_page(|(ids, impulses, _)| {
        let set = ids.iter().zip(impulses).filter(|(_, i)| **i != Impulse::default());
        pushed.extend(set.map(|(&id, _)| id));
    });
    let mut fast: Vec<(StableId, RigidBody, [f32; 3])> = Vec::new();
    world.query::<(StableId, &RigidBody, &Velocity)>()?.for_each_page(|(ids, bodies, velocities)| {
        for ((&id, body), velocity) in ids.iter().zip(bodies).zip(velocities) {
            if !body.kinematic && Vec3::from(velocity.linear).length_squared() > SLOWEST * SLOWEST {
                fast.push((id, *body, velocity.linear));
            }
        }
    });
    if fast.is_empty() && pushed.is_empty() {
        return Ok(());
    }
    fast.sort_unstable_by_key(|f| f.0);
    pushed.sort_unstable();

    let mut scene = Scene::read(world)?;
    let seconds = world.clock().step_seconds();
    let held: Vec<(StableId, StableId, Solid)> = (scene.pieces.iter())
        .filter(|(id, of)| scene.held(**id) && breakables.contains_key(of))
        .filter_map(|(&id, &of)| Some((id, of, *scene.solids.get(&id)?)))
        .collect();
    let mut free: BTreeSet<StableId> = BTreeSet::new();
    // Where things are hit from outside: the thing, and the place on it.
    let mut places: Vec<(StableId, [f64; 3])> = Vec::new();
    for (id, body, velocity) in fast {
        let Some(solid) = scene.solids.get(&id).copied() else { continue };
        let volume = 8.0 * solid.half.x * solid.half.y * solid.half.z;
        let mass = if body.mass > 0.0 { body.mass } else { body.density * volume };
        let speed = Vec3::from(velocity).length();
        if mass * speed < least {
            continue;
        }
        let own = scene.pieces.get(&id).copied();
        let joined: BTreeSet<StableId> = (scene.joints.iter())
            .filter_map(|&(_, a, b, _)| (a == id).then_some(b).or((b == id).then_some(a)))
            .collect();
        let size = solid.half.length();
        // Looked at in steps along the way it will go, none longer than its size.
        let way = Vec3::from(velocity) * seconds * AHEAD;
        let steps = ((way.length() / size.max(0.1)).ceil() as u32).clamp(1, 32);
        for &(piece, of, target) in &held {
            let breakable = &breakables[&of];
            // Most pieces are nowhere near: told apart without turning anything.
            let near_enough = size + way.length() + target.half.length();
            let apart: [f32; 3] = std::array::from_fn(|i| (target.centre[i] - solid.centre[i]) as f32);
            if Vec3::from(apart).length_squared() > near_enough * near_enough {
                continue;
            }
            if piece == id || joined.contains(&piece) || mass * speed < breakable.momentum {
                continue;
            }
            let near = (0..=steps).find_map(|step| {
                let along = (way * (step as f32 / steps as f32)).to_array();
                let at = std::array::from_fn(|i| solid.centre[i] + f64::from(along[i]));
                (target.distance(at) <= size).then_some(at)
            });
            if let Some(at) = near {
                free.insert(piece);
                // A piece of the same thing frees what it hits; anything else shakes all around.
                if own != Some(of) {
                    places.push((of, at));
                }
            }
        }
    }
    for id in pushed {
        if let Some(&(piece, of, solid)) = held.iter().find(|h| h.0 == id) {
            free.insert(piece);
            places.push((of, solid.centre));
        }
    }
    for (of, at) in places {
        let radius = breakables[&of].radius;
        free.extend(held.iter().filter(|h| h.1 == of && h.2.distance(at) <= radius).map(|h| h.0));
    }
    if scene.release(world, free) {
        scene.settle(world, &breakables);
    }
    Ok(())
}

/// A number for each thing that can carry a piece, unsorted, and their sum. It changes when a
/// fixed shape is moved.
fn carriers(world: &mut World) -> Result<(u64, Vec<u64>)> {
    fn number(kind: u64, id: StableId, place: [f64; 3]) -> u64 {
        let mut hasher = Hasher64::new();
        hasher.write_u64(kind);
        hasher.write_u64(id.get());
        place.iter().for_each(|x| hasher.write_u64(x.to_bits()));
        hasher.finish()
    }
    let mut out = Vec::new();
    macro_rules! fixed {
        ($($shape:ty),*) => {
            $(world
                .query_filtered::<(StableId, &Transform), (With<$shape>, Without<RigidBody>, Without<Trigger>)>()?
                .for_each_page(|(ids, at)| out.extend(ids.iter().zip(at).map(|(&id, t)| number(0, id, t.position))));)*
        };
    }
    fixed!(BoxShape, SphereShape, CapsuleShape, HullShape);
    world.query_filtered::<StableId, With<Piece>>()?.for_each_page(|ids| {
        out.extend(ids.iter().map(|&id| number(1, id, [0.0; 3])));
    });
    world.query::<(StableId, &Joint)>()?.for_each_page(|(ids, joints)| {
        out.extend(ids.iter().zip(joints).filter(|j| !j.1.broken).map(|(&id, _)| number(2, id, [0.0; 3])));
    });
    Ok((out.iter().fold(0, |sum, &n| sum.wrapping_add(n)), out))
}

/// After the step: what broke in it, or was taken away since the last one, may have been what
/// carried something.
fn after_breaks(world: &mut World) -> Result<()> {
    let breakables = breakables(world)?;
    if breakables.is_empty() {
        return Ok(());
    }
    let broken = world.resource::<Events<JointBroke>>().is_some_and(|e| !e.read().is_empty());
    let (sum, mut items) = carriers(world)?;
    let seen = world.resource::<Carriers>().cloned().unwrap_or_default();
    if !broken && seen.sum == Some(sum) {
        return Ok(());
    }
    items.sort_unstable();
    // Only a loss is looked into: a piece placed before what will carry it stays where it is.
    let lost = seen.items.iter().any(|old| items.binary_search(old).is_err());
    let mut kept = (sum, items);
    if broken || lost {
        Scene::read(world)?.settle(world, &breakables);
        kept = carriers(world)?;
        kept.1.sort_unstable();
    }
    world.insert_resource(Carriers { sum: Some(kept.0), items: Arc::new(kept.1) });
    Ok(())
}
