//! Looking into a World from outside: a copy to try things on, the hash part by part, when a
//! component was written and how much room things take.

use crate::field::Value;
use crate::table::{Entity, Table};
use crate::world::World;
use std::collections::BTreeMap;
use valkyrie_core::{Hasher64, Result, Rng, StableId, mix64};

impl World {
    /// Another World with the same state and component types, to change without touching this
    /// one. Pages are shared until one of the two writes them, so it is cheap. Systems need a
    /// schedule of their own for it.
    ///
    /// ```
    /// use valkyrie_ecs::World;
    ///
    /// let world = World::new(3);
    /// let mut branch = world.fork();
    /// assert_eq!(branch.state_hash(), world.state_hash());
    /// branch.stream("wind").next_u64();
    /// assert_ne!(branch.state_hash(), world.state_hash());
    /// ```
    pub fn fork(&self) -> World {
        self.copy_of()
    }

    /// The state in named parts: each component, each resource and random stream that counts,
    /// the entity IDs and the clock. When two state hashes differ, the parts say where.
    pub fn state_parts(&self) -> Vec<(String, u64)> {
        // Fills the hash kept with every column.
        self.state_hash();
        let mut components: BTreeMap<&str, u64> = BTreeMap::new();
        let mut ids = 0u64;
        for table in &self.state.tables {
            for page in &table.pages {
                for id in &page.ids {
                    ids = ids.wrapping_add(mix64(id.get()));
                }
                for (slot, component) in page.slots.iter().zip(&table.components) {
                    let hash = slot.hash.get().copied().expect("filled by state_hash");
                    let sum = components.entry(self.registry.info(*component).name).or_default();
                    *sum = sum.wrapping_add(hash);
                }
            }
        }
        let mut parts: Vec<(String, u64)> = components.into_iter().map(|(n, h)| (n.to_string(), h)).collect();
        parts.push(("entities".into(), ids));
        let mut clock = Hasher64::new();
        clock.write_u64(self.state.clock.tick().0);
        clock.write_u64(u64::from(self.state.clock.rate()));
        parts.push(("clock".into(), clock.finish()));
        let (seed, count) = self.state.ids.state();
        let mut counter = Hasher64::new();
        counter.write_u64(seed);
        counter.write_u64(count);
        parts.push(("id counter".into(), counter.finish()));
        parts.extend(self.resource_hashes().into_iter().map(|(n, h)| (format!("resource {n}"), h)));
        for (name, rng) in &self.state.streams {
            if *rng != Rng::stream(self.state.seed, name) {
                let mut hasher = Hasher64::new();
                rng.state().iter().for_each(|s| hasher.write_u64(*s));
                parts.push((format!("random stream {name}"), hasher.finish()));
            }
        }
        for (name, &number) in self.state.memories.iter().filter(|m| *m.1 != 0) {
            let mut hasher = Hasher64::new();
            hasher.write_u64(number);
            parts.push((format!("memory of system {name}"), hasher.finish()));
        }
        parts
    }

    /// The write stamp of the page that holds an entity's component. Compare it with
    /// [`World::change_stamp`], or ask the schedule who had it.
    pub fn last_write(&self, entity: Entity, component: &str) -> Option<u64> {
        let id = self.registry.named(component).ok()?;
        let at = self.state.entities.location(entity)?;
        let table: &Table = &self.state.tables[at.table as usize];
        Some(table.pages[at.page as usize].slots[table.column_of(id)?].changed)
    }

    /// One field of every entity that has the component, in ID order. For checks and queries
    /// over the whole World.
    ///
    /// ```
    /// use valkyrie_ecs::{Component, Value, World};
    ///
    /// /// Health.
    /// #[derive(Component, Clone, Copy, Default)]
    /// struct Health {
    ///     /// Points left.
    ///     #[field(units = "points")]
    ///     points: u32,
    /// }
    ///
    /// let mut world = World::new(1);
    /// world.spawn((Health { points: 3 },))?;
    /// let all = world.column_values("Health", "points")?;
    /// assert_eq!(all[0].1, Value::UInt(3));
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn column_values(&self, component: &str, field: &str) -> Result<Vec<(StableId, Value)>> {
        let id = self.registry.named(component)?;
        let index = self.registry.info(id).field_index(field)?;
        let stores = self.stores();
        let mut all = Vec::new();
        for table in &self.state.tables {
            let Some(column) = table.column_of(id) else { continue };
            for page in &table.pages {
                let data = &page.slots[column].data;
                for (row, entity) in page.ids.iter().enumerate() {
                    all.push((*entity, data.field(row, index, stores).expect("the field exists")));
                }
            }
        }
        all.sort_unstable_by_key(|(entity, _)| *entity);
        Ok(all)
    }

    /// Bytes of component data, by component name, without spare capacity or side stores.
    pub fn memory(&self) -> Vec<(&'static str, usize)> {
        let mut bytes: BTreeMap<&'static str, usize> = BTreeMap::new();
        for table in &self.state.tables {
            let rows: usize = table.pages.iter().map(|p| p.ids.len()).sum();
            for component in &table.components {
                let info = self.registry.info(*component);
                *bytes.entry(info.name).or_default() += rows * info.size;
            }
        }
        bytes.into_iter().collect()
    }
}
