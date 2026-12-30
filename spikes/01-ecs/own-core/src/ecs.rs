//! A deliberately small archetype ECS: enough to measure what an own core costs
//! and gains. Components are `Copy`; a column is an aligned byte buffer.

use std::any::TypeId;
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Entity {
    pub index: u32,
    pub generation: u32,
}

struct Column {
    size: usize,
    data: Vec<u128>, // 16-byte alignment
}

impl Column {
    fn reserve_rows(&mut self, rows: usize) {
        let words = (rows * self.size).div_ceil(16);
        if words > self.data.len() {
            self.data.resize(words.next_power_of_two(), 0);
        }
    }
    fn ptr(&self, row: usize) -> *mut u8 {
        unsafe { (self.data.as_ptr() as *mut u8).add(row * self.size) }
    }
}

struct Archetype {
    mask: u64,
    entities: Vec<Entity>,
    columns: Vec<Option<Column>>, // indexed by component id
}

impl Archetype {
    fn push(&mut self, e: Entity) -> usize {
        let row = self.entities.len();
        self.entities.push(e);
        for c in self.columns.iter_mut().flatten() {
            c.reserve_rows(row + 1);
        }
        row
    }
}

#[derive(Clone, Copy)]
struct Location {
    generation: u32,
    archetype: u32,
    row: u32,
}

#[derive(Default)]
pub struct World {
    ids: HashMap<TypeId, usize>,
    sizes: Vec<usize>,
    archetypes: Vec<Archetype>,
    by_mask: HashMap<u64, usize>,
    locations: Vec<Location>,
    free: Vec<u32>,
}

/// One archetype's worth of a component, as a typed slice.
pub struct Slice<T> {
    ptr: *mut T,
    pub len: usize,
}
unsafe impl<T: Send> Send for Slice<T> {}
impl<T> Slice<T> {
    /// Caller must not request the same component twice for one archetype.
    pub fn get<'a>(self) -> &'a mut [T] {
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.len) }
    }
}

impl World {
    pub fn register<T: Copy + 'static>(&mut self) -> usize {
        let next = self.sizes.len();
        let id = *self.ids.entry(TypeId::of::<T>()).or_insert(next);
        if id == next {
            assert!(next < 64 && align_of::<T>() <= 16);
            self.sizes.push(size_of::<T>());
        }
        id
    }

    pub fn id<T: 'static>(&self) -> usize {
        self.ids[&TypeId::of::<T>()]
    }

    fn archetype(&mut self, mask: u64) -> usize {
        if let Some(&a) = self.by_mask.get(&mask) {
            return a;
        }
        let columns = (0..64)
            .map(|i| (mask >> i & 1 == 1).then(|| Column { size: self.sizes[i], data: Vec::new() }))
            .collect();
        self.archetypes.push(Archetype { mask, entities: Vec::new(), columns });
        self.by_mask.insert(mask, self.archetypes.len() - 1);
        self.archetypes.len() - 1
    }

    pub fn spawn(&mut self, mask: u64) -> (Entity, usize, usize) {
        let a = self.archetype(mask);
        let index = self.free.pop().unwrap_or_else(|| {
            self.locations.push(Location { generation: 0, archetype: 0, row: 0 });
            self.locations.len() as u32 - 1
        });
        let generation = self.locations[index as usize].generation;
        let e = Entity { index, generation };
        let row = self.archetypes[a].push(e);
        self.locations[index as usize] = Location { generation, archetype: a as u32, row: row as u32 };
        (e, a, row)
    }

    pub fn write<T: Copy + 'static>(&mut self, a: usize, row: usize, value: T) {
        let id = self.id::<T>();
        let c = self.archetypes[a].columns[id].as_ref().expect("component not in archetype");
        unsafe { (c.ptr(row) as *mut T).write(value) }
    }

    fn remove_row(&mut self, a: usize, row: usize) {
        let arch = &mut self.archetypes[a];
        let last = arch.entities.len() - 1;
        if row != last {
            for c in arch.columns.iter().flatten() {
                unsafe { std::ptr::copy_nonoverlapping(c.ptr(last), c.ptr(row), c.size) }
            }
            let moved = arch.entities[last];
            self.locations[moved.index as usize].row = row as u32;
        }
        arch.entities.swap_remove(row);
    }

    fn location(&self, e: Entity) -> Option<Location> {
        self.locations.get(e.index as usize).copied().filter(|l| l.generation == e.generation)
    }

    pub fn despawn(&mut self, e: Entity) {
        let Some(l) = self.location(e) else { return };
        self.remove_row(l.archetype as usize, l.row as usize);
        self.locations[e.index as usize].generation += 1;
        self.free.push(e.index);
    }

    /// Add or remove components, moving the entity between archetypes.
    pub fn retag(&mut self, e: Entity, add: u64, remove: u64) {
        let Some(l) = self.location(e) else { return };
        let (from, row) = (l.archetype as usize, l.row as usize);
        let old = self.archetypes[from].mask;
        let mask = (old | add) & !remove;
        if mask == old {
            return;
        }
        let to = self.archetype(mask);
        let new_row = self.archetypes[to].push(e);
        for i in 0..64 {
            if (old & mask) >> i & 1 == 1 {
                let src = self.archetypes[from].columns[i].as_ref().unwrap();
                let dst = self.archetypes[to].columns[i].as_ref().unwrap();
                unsafe { std::ptr::copy_nonoverlapping(src.ptr(row), dst.ptr(new_row), src.size) }
            }
        }
        self.remove_row(from, row);
        self.locations[e.index as usize] = Location { generation: e.generation, archetype: to as u32, row: new_row as u32 };
    }

    /// Indices of archetypes that have every component in `with`.
    pub fn matching(&self, with: u64) -> impl Iterator<Item = usize> + '_ {
        (0..self.archetypes.len()).filter(move |&a| self.archetypes[a].mask & with == with)
    }

    pub fn mask(&self, a: usize) -> u64 {
        self.archetypes[a].mask
    }

    pub fn entities(&self, a: usize) -> &[Entity] {
        &self.archetypes[a].entities
    }

    pub fn slice<T: 'static>(&self, a: usize) -> Slice<T> {
        let arch = &self.archetypes[a];
        let c = arch.columns[self.id::<T>()].as_ref().expect("component not in archetype");
        Slice { ptr: c.ptr(0) as *mut T, len: arch.entities.len() }
    }
}
