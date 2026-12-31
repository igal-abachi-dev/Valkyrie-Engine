//! The World: the one owner of the game state.

use crate::component::{Column, Component, ComponentId, ComponentInfo, Registry, typed, typed_mut, unshare};
use crate::field::Value;
use crate::query::{Query, QueryData, QueryFilter, QueryPlan, Request, distribute};
use crate::resource::{AnyResource, Resource};
use crate::store::Stores;
use crate::table::{Entity, Table};
use std::any::TypeId;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use valkyrie_core::{Clock, Error, IdSource, Result, Rng, StableId, ThreadPool};

static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy)]
pub(crate) struct Location {
    pub table: u32,
    pub page: u32,
    pub row: u32,
}

#[derive(Clone)]
struct EntitySlot {
    generation: u32,
    location: Option<Location>,
    id: StableId,
}

/// Where each entity is.
#[derive(Clone, Default)]
pub(crate) struct Entities {
    slots: Vec<EntitySlot>,
    free: Vec<u32>,
    pub by_id: BTreeMap<StableId, Entity>,
}

impl Entities {
    pub fn location(&self, entity: Entity) -> Option<Location> {
        let slot = self.slots.get(entity.index as usize)?;
        slot.location.filter(|_| slot.generation == entity.generation)
    }

    pub fn id(&self, entity: Entity) -> Option<StableId> {
        self.location(entity)?;
        Some(self.slots[entity.index as usize].id)
    }

    fn reserve(&mut self) -> Entity {
        match self.free.pop() {
            Some(index) => Entity { index, generation: self.slots[index as usize].generation },
            None => {
                self.slots.push(EntitySlot { generation: 0, location: None, id: StableId::NONE });
                Entity { index: self.slots.len() as u32 - 1, generation: 0 }
            }
        }
    }

    fn set(&mut self, entity: Entity, location: Location) {
        self.slots[entity.index as usize].location = Some(location);
    }

    fn release(&mut self, entity: Entity) {
        let slot = &mut self.slots[entity.index as usize];
        slot.location = None;
        slot.generation = slot.generation.wrapping_add(1);
        self.free.push(entity.index);
    }
}

/// Everything a snapshot keeps.
#[derive(Clone)]
pub(crate) struct State {
    pub tables: Vec<Table>,
    table_of: BTreeMap<Vec<ComponentId>, u32>,
    pub entities: Entities,
    pub ids: IdSource,
    pub resources: Vec<Box<dyn AnyResource>>,
    pub clock: Clock,
    pub seed: u64,
    pub streams: BTreeMap<String, Rng>,
    /// One number for each system described at run time that asks for it.
    pub memories: BTreeMap<String, u64>,
}

#[derive(Clone)]
pub(crate) enum Pool {
    Global,
    Own(Arc<ThreadPool>),
}

impl Pool {
    pub fn get(&self) -> &ThreadPool {
        match self {
            Pool::Global => ThreadPool::global(),
            Pool::Own(pool) => pool,
        }
    }
}

/// The values a new or changed entity gets: a column per component, each with one row.
#[derive(Default)]
pub struct EntityData {
    parts: BTreeMap<ComponentId, Box<dyn Column>>,
}

/// Entities made of plain-data components, plus resources, the clock and the random streams.
///
/// Changes made through these methods happen at once. Inside a system they go through
/// [`crate::Commands`] instead.
///
/// ```
/// use valkyrie_ecs::{Component, World};
///
/// /// Where it is.
/// #[derive(Component, Clone, Copy, Default)]
/// struct Position {
///     /// Metres east.
///     #[field(units = "m")]
///     x: f32,
/// }
///
/// let mut world = World::new(7);
/// let lamp = world.spawn((Position { x: 3.0 },))?;
/// let id = world.id(lamp).unwrap();
/// assert_eq!(world.entity(id), Some(lamp));
/// world.despawn(lamp);
/// assert_eq!(world.len(), 0);
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub struct World {
    pub(crate) registry: Registry,
    pub(crate) state: State,
    /// The stamp of the latest write; only compared, never part of the state.
    pub(crate) stamp: u64,
    pub(crate) pool: Pool,
    /// Tells worlds apart for schedules. Not part of the state.
    pub(crate) instance: u64,
    resource_ids: BTreeMap<TypeId, usize>,
    /// Resources that code knowing only names can read. Not part of the state.
    pub(crate) published: BTreeMap<&'static str, crate::dynamic::Published>,
}

/// Component values on their way into the World, before their types are looked up.
#[derive(Default)]
pub struct BundleParts {
    list: Vec<(Register, Box<dyn Column>)>,
}

/// Looks up (or adds) the number of one component type.
pub(crate) type Register = fn(&mut Registry) -> Result<ComponentId>;

pub(crate) fn register_type<C: Component>(registry: &mut Registry) -> Result<ComponentId> {
    registry.register::<C>()
}

impl BundleParts {
    fn add<C: Component>(&mut self, value: C) {
        self.list.push((register_type::<C>, Box::new(vec![value])));
    }

    /// Looks the types up and gathers the values for one entity.
    pub(crate) fn data(self, registry: &mut Registry) -> Result<EntityData> {
        let mut data = EntityData::default();
        for (register, column) in self.list {
            let id = register(registry)?;
            if data.parts.insert(id, column).is_some() {
                return Err(Error::new(
                    "ecs.component_twice",
                    format!("`{}` is given twice", registry.info(id).name),
                    "give each component once",
                ));
            }
        }
        Ok(data)
    }
}

/// A tuple of components given to [`World::spawn`].
pub trait Bundle {
    /// Hands over the values.
    #[doc(hidden)]
    fn parts(self, out: &mut BundleParts);
}

macro_rules! bundle {
    ($($name:ident),*) => {
        impl<$($name: Component),*> Bundle for ($($name,)*) {
            #[allow(non_snake_case, unused_variables)]
            fn parts(self, out: &mut BundleParts) {
                let ($($name,)*) = self;
                $(out.add($name);)*
            }
        }
    };
}

bundle!();
bundle!(A);
bundle!(A, B);
bundle!(A, B, C);
bundle!(A, B, C, D);
bundle!(A, B, C, D, E);
bundle!(A, B, C, D, E, F);
bundle!(A, B, C, D, E, F, G);
bundle!(A, B, C, D, E, F, G, H);

impl World {
    /// An empty world. `seed` starts the random streams and the IDs of spawned entities.
    pub fn new(seed: u64) -> Self {
        let mut world = World {
            registry: Registry::default(),
            state: State {
                tables: Vec::new(),
                table_of: BTreeMap::new(),
                entities: Entities::default(),
                ids: IdSource::new(seed),
                resources: Vec::new(),
                clock: Clock::default(),
                seed,
                streams: BTreeMap::new(),
                memories: BTreeMap::new(),
            },
            stamp: 0,
            pool: Pool::Global,
            instance: NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed),
            resource_ids: BTreeMap::new(),
            published: BTreeMap::new(),
        };
        world.insert_resource(Stores::default());
        world
    }

    pub(crate) fn copy_of(&self) -> World {
        World {
            registry: self.registry.clone(),
            state: self.state.clone(),
            stamp: self.stamp,
            pool: self.pool.clone(),
            instance: NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed),
            resource_ids: self.resource_ids.clone(),
            published: self.published.clone(),
        }
    }
    /// The pool given to [`World::use_pool`], for work that outlives a borrow of the World,
    /// such as another library's tasks. `None` when the World uses [`ThreadPool::global`].
    ///
    /// ```
    /// use valkyrie_ecs::World;
    ///
    /// assert!(World::new(1).shared_pool().is_none());
    /// ```
    pub fn shared_pool(&self) -> Option<Arc<ThreadPool>> {
        match &self.pool {
            Pool::Global => None,
            Pool::Own(pool) => Some(pool.clone()),
        }
    }

    /// Uses a pool of its own, for tests that compare thread counts.
    pub fn use_pool(&mut self, pool: Arc<ThreadPool>) {
        self.pool = Pool::Own(pool);
    }

    /// The component types this world knows.
    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    /// Makes a component known by name. Spawning and querying also do this.
    pub fn register<C: Component>(&mut self) -> Result<ComponentId> {
        self.registry.register::<C>()
    }

    /// The tick clock.
    pub fn clock(&self) -> &Clock {
        &self.state.clock
    }

    /// The tick clock, to change its rate before a game starts or to feed it time.
    pub fn clock_mut(&mut self) -> &mut Clock {
        &mut self.state.clock
    }

    /// The named random stream, created from the world's seed on first use.
    pub fn stream(&mut self, name: &str) -> &mut Rng {
        let seed = self.state.seed;
        self.state.streams.entry(name.to_string()).or_insert_with(|| Rng::stream(seed, name))
    }

    /// How many entities are alive.
    pub fn len(&self) -> usize {
        self.state.entities.by_id.len()
    }

    /// True when there is no entity.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// True when the handle names a living entity.
    pub fn is_alive(&self, entity: Entity) -> bool {
        self.state.entities.location(entity).is_some()
    }

    /// The persistent ID of a living entity.
    pub fn id(&self, entity: Entity) -> Option<StableId> {
        self.state.entities.id(entity)
    }

    /// The living entity with this ID.
    pub fn entity(&self, id: StableId) -> Option<Entity> {
        self.state.entities.by_id.get(&id).copied()
    }

    /// Every ID, sorted.
    pub fn ids(&self) -> impl Iterator<Item = StableId> + '_ {
        self.state.entities.by_id.keys().copied()
    }

    pub(crate) fn next_stamp(&mut self) -> u64 {
        self.stamp += 1;
        self.stamp
    }

    /// Creates an entity with these components and a new ID.
    pub fn spawn(&mut self, bundle: impl Bundle) -> Result<Entity> {
        let id = self.fresh_id();
        self.spawn_with_id(id, bundle)
    }

    /// Creates an entity with a chosen ID, as loading a scene does.
    pub fn spawn_with_id(&mut self, id: StableId, bundle: impl Bundle) -> Result<Entity> {
        let mut parts = BundleParts::default();
        bundle.parts(&mut parts);
        let data = parts.data(&mut self.registry)?;
        self.spawn_data(id, &data)
    }

    pub(crate) fn fresh_id(&mut self) -> StableId {
        loop {
            // A scene may already use an ID the counter would give.
            let id = self.state.ids.next_id();
            if !self.state.entities.by_id.contains_key(&id) {
                return id;
            }
        }
    }

    /// Adds a component with its default value, or a field value, to data for a new entity.
    /// Ranges are checked.
    pub fn set_data(&mut self, data: &mut EntityData, component: &str, field: Option<(&str, &Value)>) -> Result<()> {
        let id = self.registry.named(component)?;
        let info = self.registry.info(id);
        let column = data.parts.entry(id).or_insert_with(|| info.one_default());
        if let Some((name, value)) = field {
            write_field(info, &mut **column, 0, name, value, stores_mut(&mut self.state.resources))?;
        }
        Ok(())
    }

    /// Creates an entity from data gathered by [`World::set_data`].
    pub fn spawn_data(&mut self, id: StableId, data: &EntityData) -> Result<Entity> {
        let parts: Vec<(ComponentId, &dyn Column, usize)> =
            data.parts.iter().map(|(c, column)| (*c, &**column, 0)).collect();
        self.spawn_parts(id, &parts)
    }

    /// `parts` is sorted by component.
    pub(crate) fn spawn_parts(&mut self, id: StableId, parts: &[(ComponentId, &dyn Column, usize)]) -> Result<Entity> {
        if id.is_none() {
            return Err(Error::new("ecs.no_id", "an entity needs an ID", "use any ID but zero"));
        }
        if self.state.entities.by_id.contains_key(&id) {
            return Err(Error::new("ecs.duplicate_id", "this ID is already in use", "give every entity its own ID")
                .with_entity(id));
        }
        let table = self.table_for(parts.iter().map(|p| p.0).collect());
        let stamp = self.next_stamp();
        let entity = self.state.entities.reserve();
        let (page, row) = self.state.tables[table as usize].push(&self.registry, entity, id, stamp, |component| {
            let part = &parts[parts.binary_search_by_key(&component, |p| p.0).expect("every column has a value")];
            (part.1, part.2)
        });
        self.state.entities.set(entity, Location { table, page, row });
        self.state.entities.slots[entity.index as usize].id = id;
        self.state.entities.by_id.insert(id, entity);
        Ok(entity)
    }

    fn table_for(&mut self, components: Vec<ComponentId>) -> u32 {
        if let Some(table) = self.state.table_of.get(&components) {
            return *table;
        }
        let index = self.state.tables.len() as u32;
        self.state.table_of.insert(components.clone(), index);
        self.state.tables.push(Table { components, pages: Vec::new() });
        index
    }

    fn remove_row(&mut self, location: Location, stamp: u64) {
        let table = &mut self.state.tables[location.table as usize];
        if let Some(moved) = table.remove(location.page, location.row, stamp) {
            self.state.entities.set(moved, location);
        }
    }

    /// Removes an entity. False when it was already gone.
    pub fn despawn(&mut self, entity: Entity) -> bool {
        let Some(location) = self.state.entities.location(entity) else { return false };
        let id = self.state.entities.slots[entity.index as usize].id;
        let stamp = self.next_stamp();
        self.remove_row(location, stamp);
        self.state.entities.by_id.remove(&id);
        self.state.entities.release(entity);
        true
    }

    /// Moves an entity to the table with one component more or one fewer.
    fn move_entity(
        &mut self,
        entity: Entity,
        from: Location,
        to: u32,
        added: Option<(ComponentId, &dyn Column, usize)>,
    ) {
        let stamp = self.next_stamp();
        let id = self.state.entities.slots[entity.index as usize].id;
        let [source, target] = self
            .state
            .tables
            .get_disjoint_mut([from.table as usize, to as usize])
            .expect("a move goes to another table");
        let old = &source.pages[from.page as usize];
        let (page, row) = target.push(&self.registry, entity, id, stamp, |component| match added {
            Some((c, column, row)) if c == component => (column, row),
            _ => {
                let column = source.column_of(component).expect("kept components were there before");
                (&*old.slots[column].data, from.row as usize)
            }
        });
        self.remove_row(from, stamp);
        self.state.entities.set(entity, Location { table: to, page, row });
    }

    /// Adds or replaces every component gathered in `data`.
    pub(crate) fn insert_data(&mut self, entity: Entity, data: &EntityData) {
        for (component, column) in &data.parts {
            self.insert_part(entity, *component, &**column, 0);
        }
    }

    /// Adds or replaces one component. False when the entity is gone.
    pub(crate) fn insert_part(
        &mut self,
        entity: Entity,
        component: ComponentId,
        column: &dyn Column,
        row: usize,
    ) -> bool {
        let Some(location) = self.state.entities.location(entity) else { return false };
        let table = &self.state.tables[location.table as usize];
        if let Some(index) = table.column_of(component) {
            let stamp = self.next_stamp();
            let slot = &mut self.state.tables[location.table as usize].pages[location.page as usize].slots[index];
            unshare(&mut slot.data).copy_from(location.row as usize, column, row);
            slot.touch(stamp);
        } else {
            let mut components = table.components.clone();
            components.insert(components.partition_point(|c| *c < component), component);
            let to = self.table_for(components);
            self.move_entity(entity, location, to, Some((component, column, row)));
        }
        true
    }

    /// Adds or replaces a component. False when the entity is gone.
    pub fn insert<C: Component>(&mut self, entity: Entity, value: C) -> Result<bool> {
        let component = self.registry.register::<C>()?;
        Ok(self.insert_part(entity, component, &vec![value], 0))
    }

    pub(crate) fn remove_part(&mut self, entity: Entity, component: ComponentId) -> bool {
        let Some(location) = self.state.entities.location(entity) else { return false };
        let table = &self.state.tables[location.table as usize];
        if table.column_of(component).is_none() {
            return false;
        }
        let components = table.components.iter().copied().filter(|c| *c != component).collect();
        let to = self.table_for(components);
        self.move_entity(entity, location, to, None);
        true
    }

    /// Takes a component away. False when the entity is gone or had none.
    pub fn remove<C: Component>(&mut self, entity: Entity) -> bool {
        self.registry.id::<C>().is_some_and(|c| self.remove_part(entity, c))
    }

    fn find(&self, entity: Entity, component: ComponentId) -> Option<(Location, usize)> {
        let location = self.state.entities.location(entity)?;
        let column = self.state.tables[location.table as usize].column_of(component)?;
        Some((location, column))
    }

    /// The component of an entity.
    pub fn get<C: Component>(&self, entity: Entity) -> Option<&C> {
        let (at, column) = self.find(entity, self.registry.id::<C>()?)?;
        let slot = &self.state.tables[at.table as usize].pages[at.page as usize].slots[column];
        Some(&typed::<C>(&*slot.data)[at.row as usize])
    }

    /// The component of an entity, to change. Taking it counts as a change.
    pub fn get_mut<C: Component>(&mut self, entity: Entity) -> Option<&mut C> {
        let (at, column) = self.find(entity, self.registry.id::<C>()?)?;
        let stamp = self.next_stamp();
        let slot = &mut self.state.tables[at.table as usize].pages[at.page as usize].slots[column];
        slot.touch(stamp);
        Some(&mut typed_mut::<C>(unshare(&mut slot.data))[at.row as usize])
    }

    /// The names of an entity's components, sorted.
    pub fn components_of(&self, entity: Entity) -> Vec<&'static str> {
        let Some(location) = self.state.entities.location(entity) else { return Vec::new() };
        let mut names: Vec<&str> =
            self.state.tables[location.table as usize].components.iter().map(|c| self.registry.info(*c).name).collect();
        names.sort_unstable();
        names
    }

    fn missing(&self, entity: Entity, component: &str) -> Error {
        match self.id(entity) {
            Some(id) => Error::new(
                "ecs.no_such_component",
                format!("the entity has no `{component}`"),
                "add the component first, or ask for one of its components",
            )
            .with_entity(id),
            None => Error::new("ecs.no_such_entity", "the entity is gone", "look it up again by its ID"),
        }
    }

    /// One field by name, as agents and scripts read it.
    pub fn field(&self, entity: Entity, component: &str, field: &str) -> Result<Value> {
        let id = self.registry.named(component)?;
        let index = self.registry.info(id).field_index(field)?;
        let (at, column) = self.find(entity, id).ok_or_else(|| self.missing(entity, component))?;
        let slot = &self.state.tables[at.table as usize].pages[at.page as usize].slots[column];
        Ok(slot.data.field(at.row as usize, index, self.stores()).expect("the field exists"))
    }

    /// Writes one field by name, checking its type and range.
    pub fn set_field(&mut self, entity: Entity, component: &str, field: &str, value: &Value) -> Result<()> {
        let id = self.registry.named(component)?;
        let (at, column) = self.find(entity, id).ok_or_else(|| self.missing(entity, component))?;
        let entity_id = self.state.entities.id(entity).expect("found above");
        // A refused value must not count as a write.
        let info = self.registry.info(id);
        info.field_index(field)
            .and_then(|i| info.fields[i].check_range(value))
            .map_err(|e| e.with_entity(entity_id))?;
        let stamp = self.next_stamp();
        let slot = &mut self.state.tables[at.table as usize].pages[at.page as usize].slots[column];
        slot.touch(stamp);
        write_field(
            self.registry.info(id),
            unshare(&mut slot.data),
            at.row as usize,
            field,
            value,
            stores_mut(&mut self.state.resources),
        )
        .map_err(|e| e.with_entity(entity_id))
    }

    /// Adds a component with default values, by name. False when it was already there.
    pub fn add_named(&mut self, entity: Entity, component: &str) -> Result<bool> {
        let id = self.registry.named(component)?;
        let location = self.state.entities.location(entity).ok_or_else(|| self.missing(entity, component))?;
        if self.state.tables[location.table as usize].column_of(id).is_some() {
            return Ok(false);
        }
        let default = self.registry.info(id).one_default();
        Ok(self.insert_part(entity, id, &*default, 0))
    }

    /// Takes a component away by name. False when the entity had none.
    pub fn remove_named(&mut self, entity: Entity, component: &str) -> Result<bool> {
        let id = self.registry.named(component)?;
        Ok(self.remove_part(entity, id))
    }

    /// The IDs of the entities that have all of these components, sorted.
    pub fn ids_with(&self, components: &[&str]) -> Result<Vec<StableId>> {
        let wanted: Vec<ComponentId> = components.iter().map(|c| self.registry.named(c)).collect::<Result<_>>()?;
        let mut ids: Vec<StableId> = self
            .state
            .tables
            .iter()
            .filter(|t| wanted.iter().all(|c| t.column_of(*c).is_some()))
            .flat_map(|t| t.pages.iter().flat_map(|p| p.ids.iter().copied()))
            .collect();
        ids.sort_unstable();
        Ok(ids)
    }

    /// Text and lists.
    pub fn stores(&self) -> &Stores {
        self.state.resources[0].as_any().downcast_ref().expect("the first resource")
    }

    /// Text and lists, to add to.
    pub fn stores_mut(&mut self) -> &mut Stores {
        stores_mut(&mut self.state.resources)
    }

    /// Frees the text and lists that no component points to. Returns how many.
    ///
    /// Handles kept outside components, such as in a resource, do not keep an entry alive.
    pub fn collect_garbage(&mut self) -> usize {
        let mut marks = self.stores().marks();
        for table in &self.state.tables {
            for page in &table.pages {
                for slot in &page.slots {
                    slot.data.mark(&mut marks);
                }
            }
        }
        self.stores_mut().sweep(&marks)
    }

    /// Adds or replaces the single value of a type. It is part of snapshots and the hash.
    pub fn insert_resource<R: Resource>(&mut self, value: R) {
        match self.resource_ids.get(&TypeId::of::<R>()) {
            Some(index) if *index < self.state.resources.len() => self.state.resources[*index] = Box::new(value),
            _ => {
                self.resource_ids.insert(TypeId::of::<R>(), self.state.resources.len());
                self.state.resources.push(Box::new(value));
            }
        }
    }

    pub(crate) fn resource_index<R: Resource>(&self) -> Option<usize> {
        self.resource_ids.get(&TypeId::of::<R>()).copied().filter(|i| {
            // A restored snapshot may be older than the resource.
            self.state.resources.get(*i).is_some_and(|r| r.as_any().is::<R>())
        })
    }

    /// The single value of a type.
    pub fn resource<R: Resource>(&self) -> Option<&R> {
        self.state.resources[self.resource_index::<R>()?].as_any().downcast_ref()
    }

    /// Makes every resource drop what it can build again from the World, so that this World
    /// goes on exactly as a copy of it would. Returns whether anything was dropped. Taking a
    /// checkpoint of a running World starts with this.
    ///
    /// ```
    /// use valkyrie_ecs::World;
    ///
    /// assert!(!World::new(1).drop_caches());
    /// ```
    pub fn drop_caches(&mut self) -> bool {
        self.state.resources.iter_mut().fold(false, |any, resource| resource.drop_cache() | any)
    }

    /// The single value of a type, to change.
    pub fn resource_mut<R: Resource>(&mut self) -> Option<&mut R> {
        let index = self.resource_index::<R>()?;
        self.state.resources[index].as_any_mut().downcast_mut()
    }
}

pub(crate) fn stores_mut(resources: &mut [Box<dyn AnyResource>]) -> &mut Stores {
    resources[0].as_any_mut().downcast_mut().expect("the first resource")
}

fn write_field(
    info: &ComponentInfo,
    column: &mut dyn Column,
    row: usize,
    field: &str,
    value: &Value,
    stores: &mut Stores,
) -> Result<()> {
    let index = info.field_index(field)?;
    let description = &info.fields[index];
    description.check_range(value)?;
    if column.set_field(row, index, value, stores) {
        Ok(())
    } else {
        Err(Error::new(
            "ecs.wrong_type",
            format!("{value} does not fit `{}.{field}`", info.name),
            format!("give a value of type {:?}", description.kind),
        ))
    }
}

impl World {
    /// Every entity that has what `D` asks for.
    pub fn query<D: QueryData>(&mut self) -> Result<Query<'_, D>> {
        self.query_since::<D, ()>(0)
    }

    /// Every entity that has what `D` asks for and passes the filter `F`.
    pub fn query_filtered<D: QueryData, F: QueryFilter>(&mut self) -> Result<Query<'_, D, F>> {
        self.query_since::<D, F>(0)
    }

    /// Like [`World::query_filtered`], where `Changed` means written after `since`, a number
    /// [`World::change_stamp`] returned earlier.
    pub fn query_since<D: QueryData, F: QueryFilter>(&mut self, since: u64) -> Result<Query<'_, D, F>> {
        let plan = QueryPlan::of::<D, F>(&mut self.registry)?;
        let stamp = self.next_stamp();
        let views = distribute(&mut self.state.tables, &[Request { plan: &plan, since }]).pop().expect("one query");
        Ok(Query::new(views, &self.state.entities, self.pool.get(), stamp))
    }

    /// The stamp of the latest write, to pass to [`World::query_since`] later.
    pub fn change_stamp(&self) -> u64 {
        self.stamp
    }
}
