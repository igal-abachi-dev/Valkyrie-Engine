//! Copying the World, bringing it back, and telling whether two worlds are the same.

use crate::field::Value;
use crate::table::{Page, Table};
use crate::world::{State, World};
use std::collections::BTreeSet;
use std::fmt;
use valkyrie_core::{Hasher64, Rng, StableId, Tick, canonical_f32, canonical_f64, mix64};

/// A World at one moment. Making one copies little: pages of components are shared and copied
/// only when one of the two sides writes them.
#[derive(Clone)]
pub struct Snapshot {
    state: State,
}

/// The first thing in which two worlds differ.
#[derive(Debug, Clone, PartialEq)]
pub struct Difference {
    /// The tick of the first world.
    pub tick: Tick,
    /// The entity, when the difference is in one.
    pub entity: Option<StableId>,
    /// The component or resource.
    pub what: String,
    /// The value in the first world.
    pub left: String,
    /// The value in the second.
    pub right: String,
}

impl fmt::Display for Difference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "tick {}: ", self.tick.0)?;
        if let Some(entity) = self.entity {
            write!(f, "entity {entity}, ")?;
        }
        write!(f, "{}: {} against {}", self.what, self.left, self.right)
    }
}

/// Equal as far as the state hash is concerned.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::F32(a), Value::F32(b)) => canonical_f32(*a) == canonical_f32(*b),
        (Value::F64(a), Value::F64(b)) => canonical_f64(*a) == canonical_f64(*b),
        (Value::List(a), Value::List(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b)),
        _ => a == b,
    }
}

impl World {
    /// Copies everything that makes up the state: entities, components, resources, text and
    /// lists, the clock, the ID counter and the random streams.
    ///
    /// ```
    /// use valkyrie_ecs::World;
    ///
    /// let mut world = World::new(5);
    /// let before = world.snapshot();
    /// let hash = world.state_hash();
    /// world.stream("wind").next_u64();
    /// assert_ne!(world.state_hash(), hash);
    /// world.restore(&before);
    /// assert_eq!(world.state_hash(), hash);
    /// ```
    pub fn snapshot(&self) -> Snapshot {
        Snapshot { state: self.state.clone() }
    }

    /// Goes back to a snapshot of this World. Every entity handle of that moment works again.
    /// All components count as changed afterwards, and a resource added since is kept.
    pub fn restore(&mut self, snapshot: &Snapshot) {
        let mut state = snapshot.state.clone();
        // A schedule may refer to resources that did not exist yet at the snapshot.
        state.resources.extend(self.state.resources.drain(..).skip(state.resources.len()));
        self.stamp += 1;
        for table in &mut state.tables {
            for slot in table.pages.iter_mut().flat_map(|p| &mut p.slots) {
                // The data is the snapshot's, so its cached hash stays right.
                slot.changed = self.stamp;
            }
        }
        self.state = state;
    }

    fn page_hash(&self, table: &Table, page: &Page) -> u64 {
        let mut sum = 0u64;
        for id in &page.ids {
            sum = sum.wrapping_add(mix64(id.get() ^ 0xa076_1d64_78bd_642f));
        }
        for (slot, component) in page.slots.iter().zip(&table.components) {
            let hash = slot.hash.get_or_init(|| {
                let name = self.registry.info(*component).name_hash;
                let stores = self.stores();
                let mut sum = 0u64;
                for (row, id) in page.ids.iter().enumerate() {
                    let mut hasher = Hasher64::new();
                    hasher.write_u64(name);
                    hasher.write_u64(id.get());
                    slot.data.hash_row(row, stores, &mut hasher);
                    sum = sum.wrapping_add(hasher.finish());
                }
                sum
            });
            sum = sum.wrapping_add(*hash);
        }
        sum
    }

    /// One number for the whole state, the same for equal worlds however their rows are
    /// ordered. Only pages written since the last call are read again.
    pub fn state_hash(&self) -> u64 {
        let pages: Vec<(&Table, &Page)> =
            self.state.tables.iter().flat_map(|t| t.pages.iter().map(move |p| (t, p))).collect();
        let sums = self.pool.get().map(pages, |(table, page)| self.page_hash(table, page));

        let mut hasher = Hasher64::new();
        hasher.write_u64(sums.iter().fold(0, |a: u64, b| a.wrapping_add(*b)));
        hasher.write_u64(self.len() as u64);
        hasher.write_u64(self.state.clock.tick().0);
        hasher.write_u64(u64::from(self.state.clock.rate()));
        hasher.write_u64(self.state.seed);
        let (seed, count) = self.state.ids.state();
        hasher.write_u64(seed);
        hasher.write_u64(count);
        let mut resources: Vec<_> = self.state.resources.iter().collect();
        resources.sort_by_key(|r| r.name());
        for resource in resources {
            let mut one = Hasher64::new();
            resource.hash_into(&mut one);
            hasher.write_u64(one.finish());
        }
        // A stream that has not been drawn from is the same as one not yet made.
        for (name, rng) in &self.state.streams {
            if *rng != Rng::stream(self.state.seed, name) {
                hasher.write_bytes(name.as_bytes());
                rng.state().iter().for_each(|s| hasher.write_u64(*s));
            }
        }
        hasher.finish()
    }

    /// The first difference between two worlds, looking at the clock, then the entities in ID
    /// order, then resources and random streams. `None` when their state is the same.
    pub fn first_difference(&self, other: &World) -> Option<Difference> {
        let tick = self.state.clock.tick();
        let differ = |entity: Option<StableId>, what: String, left: String, right: String| {
            Some(Difference { tick, entity, what, left, right })
        };
        if tick != other.state.clock.tick() {
            return differ(None, "tick".into(), tick.0.to_string(), other.state.clock.tick().0.to_string());
        }
        let ids: BTreeSet<StableId> = self.ids().chain(other.ids()).collect();
        for id in ids {
            let (Some(a), Some(b)) = (self.entity(id), other.entity(id)) else {
                let word = |w: &World| if w.entity(id).is_some() { "present" } else { "missing" }.to_string();
                return differ(Some(id), "entity".into(), word(self), word(other));
            };
            let (names, others) = (self.components_of(a), other.components_of(b));
            if names != others {
                return differ(Some(id), "components".into(), names.join(" "), others.join(" "));
            }
            for name in names {
                let info = self.registry.info(self.registry.named(name).expect("just listed"));
                for field in info.fields {
                    let left = self.field(a, name, field.name).expect("a listed component has its fields");
                    let right = match other.field(b, name, field.name) {
                        Ok(right) => right,
                        Err(e) => return differ(Some(id), name.into(), left.to_string(), e.message().into()),
                    };
                    if !same(&left, &right) {
                        let what = format!("{name}.{}", field.name);
                        return differ(Some(id), what, left.to_string(), right.to_string());
                    }
                }
            }
        }
        for (a, b) in self.state.resources.iter().zip(&other.state.resources) {
            let hash = |r: &dyn crate::resource::AnyResource| {
                let mut hasher = Hasher64::new();
                r.hash_into(&mut hasher);
                hasher.finish()
            };
            if a.name() != b.name() || hash(&**a) != hash(&**b) {
                return differ(None, format!("resource {}", a.name()), "one value".into(), "another".into());
            }
        }
        if self.state.resources.len() != other.state.resources.len() {
            let count = |w: &World| format!("{} resources", w.state.resources.len());
            return differ(None, "resources".into(), count(self), count(other));
        }
        if self.state.ids != other.state.ids {
            let count = |w: &World| format!("{} ids made", w.state.ids.state().1);
            return differ(None, "id counter".into(), count(self), count(other));
        }
        let names: BTreeSet<&String> = self.state.streams.keys().chain(other.state.streams.keys()).collect();
        for name in names {
            let state = |w: &World| {
                w.state.streams.get(name).copied().unwrap_or_else(|| Rng::stream(w.state.seed, name)).state()
            };
            if state(self) != state(other) {
                return differ(None, format!("random stream {name}"), "one state".into(), "another".into());
            }
        }
        None
    }
}
