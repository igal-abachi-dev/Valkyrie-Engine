//! Where things are, and the tree of parents. A child stores its parent's ID and its place
//! relative to it; its place in the world is computed.

use std::collections::{BTreeMap, BTreeSet};
use valkyrie_core::{Error, Hasher64, Quat, Result, StableId};
use valkyrie_ecs::{Changed, Component, Entity, Resource, With, Without, World};

/// Place, turn and size, relative to the parent, or to the world without one.
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct Transform {
    /// East, up and south.
    #[field(units = "m")]
    pub position: [f64; 3],
    /// A unit quaternion: x, y, z, w.
    #[field(units = "1", min = -1.0, max = 1.0)]
    pub rotation: [f32; 4],
    /// Size along each axis.
    #[field(units = "1")]
    pub scale: [f32; 3],
}

impl Default for Transform {
    fn default() -> Self {
        Transform { position: [0.0; 3], rotation: [0.0, 0.0, 0.0, 1.0], scale: [1.0; 3] }
    }
}

/// The place in the world, computed by [`propagate`] from [`Transform`] and [`Parent`]. Never
/// write it, and it is not saved in scenes.
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct GlobalTransform {
    /// East, up and south from the world's centre.
    #[field(units = "m")]
    pub position: [f64; 3],
    /// A unit quaternion: x, y, z, w.
    #[field(units = "1")]
    pub rotation: [f32; 4],
    /// Size along each axis.
    #[field(units = "1")]
    pub scale: [f32; 3],
}

impl Default for GlobalTransform {
    fn default() -> Self {
        GlobalTransform { position: [0.0; 3], rotation: [0.0, 0.0, 0.0, 1.0], scale: [1.0; 3] }
    }
}

/// The entity this one hangs on.
#[derive(Component, Clone, Copy, Default, PartialEq, Debug)]
pub struct Parent {
    /// The parent's ID.
    pub entity: StableId,
}

/// Registers the three components, as loading a scene that uses them needs.
pub fn register(world: &mut World) -> Result<()> {
    world.register::<Transform>()?;
    world.register::<GlobalTransform>()?;
    world.register::<Parent>()?;
    Ok(())
}

/// Where the child of `parent` with the local place `local` is. Scale is applied along the
/// child's own axes, so a turned child of an unevenly scaled parent is not sheared.
pub fn compose(parent: &GlobalTransform, local: &Transform) -> GlobalTransform {
    let q = parent.rotation.map(f64::from);
    let v: [f64; 3] = std::array::from_fn(|i| local.position[i] * f64::from(parent.scale[i]));
    let cross =
        |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let u = [q[0], q[1], q[2]];
    let t = cross(u, v).map(|x| 2.0 * x);
    let turned = cross(u, t);
    let position = std::array::from_fn(|i| parent.position[i] + v[i] + q[3] * t[i] + turned[i]);

    let rotation = (Quat::from_array(parent.rotation) * Quat::from_array(local.rotation)).to_array();
    GlobalTransform { position, rotation, scale: std::array::from_fn(|i| parent.scale[i] * local.scale[i]) }
}

/// What [`propagate`] remembers between calls. It is derived from the World and is not part of
/// the state.
#[derive(Clone, Default)]
struct Tree {
    since: u64,
    children: BTreeMap<StableId, Vec<StableId>>,
    parented: usize,
    /// Parents without a Transform: nothing marks them when they gain or lose it.
    bare: BTreeSet<StableId>,
}

impl Resource for Tree {
    const NAME: &'static str = "Tree";
    fn hash(&self, _: &mut Hasher64) {}
}

fn parent_of(world: &World, entity: Entity) -> Option<StableId> {
    world.get::<Parent>(entity).map(|p| p.entity).filter(|p| !p.is_none())
}

/// The global place of an entity, from its chain of parents.
fn global_of(world: &World, id: StableId, known: &mut BTreeMap<StableId, GlobalTransform>) -> Result<GlobalTransform> {
    let mut chain = Vec::new();
    let mut seen = BTreeSet::new();
    let mut at = Some(id);
    let mut global = GlobalTransform::default();
    while let Some(current) = at {
        if let Some(found) = known.get(&current) {
            global = *found;
            break;
        }
        if !seen.insert(current) {
            return Err(Error::new("scene.parent_loop", "the parents form a loop", "break the loop of Parent.entity")
                .with_entity(current));
        }
        let entity = world.entity(current).ok_or_else(|| {
            let child = chain.last().map_or(id, |(c, _)| *c);
            Error::new(
                "scene.missing_parent",
                format!("the parent {current} is gone"),
                "give the child another parent, or remove it together with its parent",
            )
            .with_entity(child)
        })?;
        chain.push((current, world.get::<Transform>(entity).copied().unwrap_or_default()));
        at = parent_of(world, entity);
    }
    for (current, local) in chain.into_iter().rev() {
        global = compose(&global, &local);
        known.insert(current, global);
    }
    Ok(global)
}

/// Brings every [`GlobalTransform`] up to date, adding it where it is missing. Call it after
/// loading and after each tick.
///
/// Things that did not move cost a glance at one number per 1,024 of them. A parent that no
/// longer exists and a loop of parents are errors.
///
/// ```
/// use valkyrie_core::StableId;
/// use valkyrie_ecs::World;
/// use valkyrie_scene::{GlobalTransform, Parent, Transform, propagate};
///
/// let mut world = World::new(1);
/// let at = |x| Transform { position: [x, 0.0, 0.0], ..Transform::default() };
/// let car = world.spawn_with_id(StableId::new(1), (at(100.0),))?;
/// let wheel = world.spawn((at(2.0), Parent { entity: StableId::new(1) }))?;
/// propagate(&mut world)?;
/// assert_eq!(world.get::<GlobalTransform>(wheel).unwrap().position[0], 102.0);
///
/// world.get_mut::<Transform>(car).unwrap().position[0] = 200.0;
/// propagate(&mut world)?;
/// assert_eq!(world.get::<GlobalTransform>(wheel).unwrap().position[0], 202.0);
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub fn propagate(world: &mut World) -> Result<()> {
    register(world)?;
    if world.resource::<Tree>().is_none() {
        world.insert_resource(Tree::default());
    }
    let since = world.resource::<Tree>().expect("inserted above").since;
    let now = world.change_stamp();

    let mut moved: BTreeSet<StableId> = BTreeSet::new();
    // Most things that move have no parent: their place comes from their own page alone, so
    // pages are done side by side. Only those whose place changed matter to their children.
    let carried: Vec<StableId> = world
        .query_since::<(StableId, &Transform, &mut GlobalTransform), (Without<Parent>, Changed<Transform>)>(since)?
        .par_map_pages(|(ids, locals, mut globals)| {
            let mut carried = Vec::new();
            for (row, (id, local)) in ids.iter().zip(locals).enumerate() {
                let global = compose(&GlobalTransform::default(), local);
                if globals[row] != global {
                    globals[row] = global;
                    carried.push(*id);
                }
            }
            carried
        })
        .concat();
    world.query_since::<StableId, (With<Parent>, Changed<Transform>)>(since)?.for_each_page(|ids| moved.extend(ids));
    // What has no GlobalTransform yet is given one below.
    world
        .query_since::<StableId, (Without<Parent>, Without<GlobalTransform>, Changed<Transform>)>(since)?
        .for_each_page(|ids| moved.extend(ids));
    let mut reparented = false;
    world.query_since::<StableId, Changed<Parent>>(since)?.for_each_page(|ids| {
        reparented = true;
        moved.extend(ids);
    });
    let parented = world.query_filtered::<StableId, With<Parent>>()?.len();
    let tree = world.resource::<Tree>().expect("inserted above");
    if reparented || parented != tree.parented {
        let mut children: BTreeMap<StableId, Vec<StableId>> = BTreeMap::new();
        world.query::<(StableId, &Parent)>()?.for_each_page(|(ids, parents)| {
            for (id, parent) in ids.iter().zip(parents) {
                if !parent.entity.is_none() {
                    children.entry(parent.entity).or_default().push(*id);
                }
            }
        });
        let tree = world.resource_mut::<Tree>().expect("inserted above");
        tree.children = children;
        tree.parented = parented;
    }
    // A parent that was deleted, or that gained or lost its Transform, leaves its children's
    // pages untouched.
    let tree = world.resource::<Tree>().expect("inserted above");
    let mut bare = BTreeSet::new();
    for (parent, children) in &tree.children {
        match world.entity(*parent) {
            None => moved.extend(children),
            Some(entity) if world.get::<Transform>(entity).is_none() => {
                bare.insert(*parent);
            }
            Some(_) => {}
        }
    }
    for parent in bare.symmetric_difference(&tree.bare) {
        moved.extend(tree.children.get(parent).into_iter().flatten());
    }
    world.resource_mut::<Tree>().expect("inserted above").bare = bare;

    let mut known = BTreeMap::new();
    let mut work: Vec<StableId> = moved.iter().copied().collect();
    let tree = world.resource::<Tree>().expect("inserted above");
    if !tree.children.is_empty() {
        let below = carried.iter().filter_map(|id| tree.children.get(id)).flatten();
        work.extend(below.filter(|c| !moved.contains(c)));
    }
    while let Some(id) = work.pop() {
        let Some(entity) = world.entity(id) else { continue };
        // Also finds loops, so that a loop of bare parents cannot go round for ever.
        let global = global_of(world, id, &mut known)?;
        // A node without a Transform has no place of its own but passes its parent's on.
        if world.get::<Transform>(entity).is_some() {
            if world.get::<GlobalTransform>(entity) == Some(&global) {
                continue;
            }
            match world.get_mut::<GlobalTransform>(entity) {
                Some(current) => *current = global,
                None => {
                    world.insert(entity, global)?;
                }
            }
        }
        let children = world.resource::<Tree>().expect("inserted above").children.get(&id);
        work.extend(children.into_iter().flatten().filter(|c| !moved.contains(c)));
    }
    world.resource_mut::<Tree>().expect("inserted above").since = now;
    Ok(())
}
