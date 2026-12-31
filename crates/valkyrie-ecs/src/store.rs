//! Side stores: text and lists live here, and components hold a small handle.
//!
//! An entry never changes; a new value is a new entry. Entries that no component points to are
//! freed by [`crate::World::collect_garbage`], which the engine calls between ticks, once a
//! second at 60 ticks a second. So keep a handle in a component: one held anywhere else, such as
//! in a resource or a system, stops working.

use crate::field::Item;
use std::any::Any;
use std::collections::BTreeSet;
use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
struct Handle {
    // 0 is "empty"; otherwise the entry's index plus one.
    slot: u32,
    generation: u32,
}

/// A handle to a piece of text. The default handle is the empty text.
///
/// ```
/// use valkyrie_ecs::{Stores, Text};
///
/// let mut stores = Stores::default();
/// let name = stores.add_text("sedan");
/// assert_eq!(stores.text(name), Some("sedan"));
/// assert_eq!(stores.text(Text::default()), Some(""));
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Text(Handle);

/// A handle to a list of values. The default handle is the empty list.
///
/// ```
/// use valkyrie_ecs::Stores;
///
/// let mut stores = Stores::default();
/// let route = stores.add_list(&[[0.0_f32, 1.0], [2.0, 3.0]]);
/// assert_eq!(stores.list(route).unwrap().len(), 2);
/// ```
pub struct List<T> {
    handle: Handle,
    item: PhantomData<fn() -> T>,
}

impl<T> Clone for List<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for List<T> {}
impl<T> Default for List<T> {
    fn default() -> Self {
        List { handle: Handle::default(), item: PhantomData }
    }
}
impl<T> PartialEq for List<T> {
    fn eq(&self, other: &Self) -> bool {
        self.handle == other.handle
    }
}
impl<T> fmt::Debug for List<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "List({}.{})", self.handle.slot, self.handle.generation)
    }
}

type AnyList = Arc<dyn Any + Send + Sync>;

#[derive(Clone)]
struct Entries<T> {
    entries: Vec<(u32, Option<T>)>,
    // Lowest first, so that reuse does not depend on the order things were freed in.
    free: BTreeSet<u32>,
}

impl<T> Default for Entries<T> {
    fn default() -> Self {
        Entries { entries: Vec::new(), free: BTreeSet::new() }
    }
}

impl<T> Entries<T> {
    fn add(&mut self, value: T) -> Handle {
        match self.free.pop_first() {
            Some(index) => {
                let entry = &mut self.entries[index as usize];
                entry.1 = Some(value);
                Handle { slot: index + 1, generation: entry.0 }
            }
            None => {
                self.entries.push((0, Some(value)));
                Handle { slot: self.entries.len() as u32, generation: 0 }
            }
        }
    }

    fn get(&self, handle: Handle) -> Option<&T> {
        let entry = self.entries.get(handle.slot.checked_sub(1)? as usize)?;
        entry.1.as_ref().filter(|_| entry.0 == handle.generation)
    }

    fn sweep(&mut self, kept: &[bool]) -> usize {
        let mut freed = 0;
        for (index, entry) in self.entries.iter_mut().enumerate() {
            if entry.1.is_some() && !kept.get(index).copied().unwrap_or(false) {
                entry.0 = entry.0.wrapping_add(1);
                entry.1 = None;
                self.free.insert(index as u32);
                freed += 1;
            }
        }
        freed
    }

    fn used(&self) -> usize {
        self.entries.len() - self.free.len()
    }
}

/// The text and lists of one World.
#[derive(Clone, Default)]
pub struct Stores {
    texts: Entries<Arc<str>>,
    lists: Entries<AnyList>,
}

impl Stores {
    /// Keeps a text and returns its handle.
    pub fn add_text(&mut self, text: &str) -> Text {
        if text.is_empty() {
            return Text::default();
        }
        Text(self.texts.add(Arc::from(text)))
    }

    /// The text of a handle; `None` when it was freed.
    pub fn text(&self, handle: Text) -> Option<&str> {
        if handle.0.slot == 0 {
            return Some("");
        }
        self.texts.get(handle.0).map(|t| &**t)
    }

    /// Keeps a list and returns its handle.
    pub fn add_list<T: Item>(&mut self, items: &[T]) -> List<T> {
        if items.is_empty() {
            return List::default();
        }
        let handle = self.lists.add(Arc::new(items.to_vec()));
        List { handle, item: PhantomData }
    }

    /// The list of a handle; `None` when it was freed.
    pub fn list<T: Item>(&self, list: List<T>) -> Option<&[T]> {
        if list.handle.slot == 0 {
            return Some(&[]);
        }
        self.lists.get(list.handle)?.downcast_ref::<Vec<T>>().map(Vec::as_slice)
    }

    /// How many texts and lists are kept.
    pub fn len(&self) -> usize {
        self.texts.used() + self.lists.used()
    }

    /// True when nothing is kept.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub(crate) fn marks(&self) -> Marks {
        Marks { texts: vec![false; self.texts.entries.len()], lists: vec![false; self.lists.entries.len()] }
    }

    /// Frees what was not marked, in index order. Returns how many.
    pub(crate) fn sweep(&mut self, marks: &Marks) -> usize {
        self.texts.sweep(&marks.texts) + self.lists.sweep(&marks.lists)
    }
}

/// Which entries are still in use, collected before freeing the others.
pub struct Marks {
    texts: Vec<bool>,
    lists: Vec<bool>,
}

impl Marks {
    fn set(marks: &mut [bool], handle: Handle) {
        if let Some(mark) = handle.slot.checked_sub(1).and_then(|i| marks.get_mut(i as usize)) {
            *mark = true;
        }
    }

    /// Keeps a text.
    pub fn text(&mut self, handle: Text) {
        Self::set(&mut self.texts, handle.0);
    }

    /// Keeps a list.
    pub fn list<T>(&mut self, list: List<T>) {
        Self::set(&mut self.lists, list.handle);
    }
}
