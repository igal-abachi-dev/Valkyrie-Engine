//! Creating, deleting and changing what entities are made of, from inside a system. Nothing
//! happens until every system of the tick has run.

use crate::component::{Column, Component};
use crate::table::Entity;
use crate::world::{Bundle, BundleParts, Register, World, register_type};
use valkyrie_core::{Result, StableId};

enum Operation {
    Spawn(Option<StableId>, BundleParts),
    Despawn(Entity),
    Insert(Entity, Register, Box<dyn Column>),
    Remove(Entity, Register),
}

/// What one system asked for, in the order it asked.
#[derive(Default)]
pub(crate) struct CommandBuffer {
    operations: Vec<Operation>,
}

/// Queues changes. They are applied at the end of the tick in the order of the schedule, then
/// in the order asked, so the result does not depend on threads. A change that fails, such as
/// an ID in use, makes the tick return its error; the other changes are still applied.
///
/// A change to an entity that is gone by then does nothing: two systems may both despawn it.
/// A new entity gets its ID when it is made, so it cannot be named before the next tick
/// unless you choose its ID with [`Commands::spawn_with_id`].
///
/// ```
/// use valkyrie_ecs::{Commands, Component, Entity, Query, Schedule, World};
///
/// /// Ticks left to live.
/// #[derive(Component, Clone, Copy, Default)]
/// struct Life {
///     /// Ticks.
///     #[field(units = "ticks")]
///     left: u32,
/// }
///
/// fn expire(mut query: Query<(Entity, &mut Life)>, mut commands: Commands) {
///     query.for_each_page(|(entities, mut lives)| {
///         for (entity, life) in entities.iter().zip(lives.iter_mut()) {
///             life.left = life.left.saturating_sub(1);
///             if life.left == 0 {
///                 commands.despawn(*entity);
///             }
///         }
///     });
/// }
///
/// let mut world = World::new(1);
/// world.spawn((Life { left: 1 },))?;
/// let mut schedule = Schedule::new();
/// schedule.add("expire", expire);
/// schedule.run(&mut world)?;
/// assert!(world.is_empty());
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub struct Commands<'w> {
    buffer: &'w mut CommandBuffer,
}

impl<'w> Commands<'w> {
    pub(crate) fn new(buffer: &'w mut CommandBuffer) -> Self {
        Commands { buffer }
    }

    /// Creates an entity.
    pub fn spawn(&mut self, bundle: impl Bundle) {
        self.queue_spawn(None, bundle);
    }

    /// Creates an entity with a chosen ID. An ID in use is an error of the tick.
    pub fn spawn_with_id(&mut self, id: StableId, bundle: impl Bundle) {
        self.queue_spawn(Some(id), bundle);
    }

    fn queue_spawn(&mut self, id: Option<StableId>, bundle: impl Bundle) {
        let mut parts = BundleParts::default();
        bundle.parts(&mut parts);
        self.buffer.operations.push(Operation::Spawn(id, parts));
    }

    /// Deletes an entity.
    pub fn despawn(&mut self, entity: Entity) {
        self.buffer.operations.push(Operation::Despawn(entity));
    }

    /// Adds a component or replaces its value.
    pub fn insert<C: Component>(&mut self, entity: Entity, value: C) {
        self.buffer.operations.push(Operation::Insert(entity, register_type::<C>, Box::new(vec![value])));
    }

    /// Takes a component away.
    pub fn remove<C: Component>(&mut self, entity: Entity) {
        self.buffer.operations.push(Operation::Remove(entity, register_type::<C>));
    }
}

impl CommandBuffer {
    /// Applies every queued change. One that fails does not stop the rest; the first error is
    /// returned.
    pub fn apply(&mut self, world: &mut World) -> Result<()> {
        let mut first = Ok(());
        for operation in self.operations.drain(..) {
            first = first.and(apply_one(operation, world));
        }
        first
    }
}

fn apply_one(operation: Operation, world: &mut World) -> Result<()> {
    match operation {
        Operation::Spawn(id, parts) => {
            let data = parts.data(&mut world.registry)?;
            let id = id.unwrap_or_else(|| world.fresh_id());
            world.spawn_data(id, &data)?;
        }
        Operation::Despawn(entity) => {
            world.despawn(entity);
        }
        Operation::Insert(entity, register, column) => {
            let component = register(&mut world.registry)?;
            world.insert_part(entity, component, &*column, 0);
        }
        Operation::Remove(entity, register) => {
            let component = register(&mut world.registry)?;
            world.remove_part(entity, component);
        }
    }
    Ok(())
}
