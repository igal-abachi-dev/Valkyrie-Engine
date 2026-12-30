//! Entities with the same set of components share a table; a table is split into pages.

use crate::component::{Column, ComponentId, Registry};
use std::sync::{Arc, OnceLock};
use valkyrie_core::StableId;

/// Rows in one page.
pub const PAGE_ROWS: usize = 1024;

/// A fast handle to an entity, valid in one run of one World. It is never saved and never
/// stored in a component: use its `StableId` for that.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Entity {
    pub(crate) index: u32,
    pub(crate) generation: u32,
}

impl Entity {
    /// A number for logs, unique among living entities of one World.
    pub fn to_bits(self) -> u64 {
        u64::from(self.generation) << 32 | u64::from(self.index)
    }
}

/// One component of one page.
#[derive(Clone)]
pub(crate) struct Slot {
    pub data: Arc<dyn Column>,
    /// The stamp of the system run or structural change that last wrote here.
    pub changed: u64,
    /// The hash of this page and component, until something changes it.
    pub hash: OnceLock<u64>,
}

impl Slot {
    pub fn touch(&mut self, stamp: u64) {
        self.changed = stamp;
        self.hash = OnceLock::new();
    }
}

#[derive(Clone)]
pub(crate) struct Page {
    pub entities: Vec<Entity>,
    pub ids: Vec<StableId>,
    /// In the order of the table's components.
    pub slots: Vec<Slot>,
}

/// All pages but the last are full.
#[derive(Clone)]
pub(crate) struct Table {
    /// Sorted.
    pub components: Vec<ComponentId>,
    pub pages: Vec<Page>,
}

impl Table {
    pub fn column_of(&self, component: ComponentId) -> Option<usize> {
        self.components.binary_search(&component).ok()
    }

    pub fn len(&self) -> usize {
        self.pages.last().map_or(0, |last| (self.pages.len() - 1) * PAGE_ROWS + last.entities.len())
    }

    /// Adds a row. `source` gives, for each column of this table, where its value comes from.
    pub fn push<'a>(
        &mut self,
        registry: &Registry,
        entity: Entity,
        id: StableId,
        stamp: u64,
        source: impl Fn(ComponentId) -> (&'a dyn Column, usize),
    ) -> (u32, u32) {
        if self.pages.last().is_none_or(|p| p.entities.len() == PAGE_ROWS) {
            let slots = self
                .components
                .iter()
                .map(|c| Slot { data: Arc::from((registry.info(*c).new_column)()), changed: stamp, hash: OnceLock::new() })
                .collect();
            self.pages.push(Page { entities: Vec::new(), ids: Vec::new(), slots });
        }
        let page_index = self.pages.len() - 1;
        let page = &mut self.pages[page_index];
        let row = page.entities.len();
        page.entities.push(entity);
        page.ids.push(id);
        for (slot, component) in page.slots.iter_mut().zip(&self.components) {
            let (column, from) = source(*component);
            crate::component::unshare(&mut slot.data).push_from(column, from);
            slot.touch(stamp);
        }
        (page_index as u32, row as u32)
    }

    /// Removes a row by moving the table's last row into its place. Returns the entity that
    /// moved, if one did.
    pub fn remove(&mut self, page: u32, row: u32, stamp: u64) -> Option<Entity> {
        let (page, row) = (page as usize, row as usize);
        let last_page = self.pages.len() - 1;
        let last_row = self.pages[last_page].entities.len() - 1;
        let moved = if (page, row) == (last_page, last_row) {
            None
        } else {
            Some(self.pages[last_page].entities[last_row])
        };
        if page == last_page {
            let target = &mut self.pages[page];
            target.entities.swap_remove(row);
            target.ids.swap_remove(row);
            for slot in &mut target.slots {
                crate::component::unshare(&mut slot.data).swap_remove_row(row);
                slot.touch(stamp);
            }
        } else {
            let [target, last] = self.pages.get_disjoint_mut([page, last_page]).expect("two pages of the table");
            target.entities[row] = last.entities.pop().expect("the last page is not empty");
            target.ids[row] = last.ids.pop().expect("as many ids as entities");
            for (to, from) in target.slots.iter_mut().zip(&mut last.slots) {
                crate::component::unshare(&mut to.data).copy_from(row, &*from.data, last_row);
                crate::component::unshare(&mut from.data).pop_row();
                to.touch(stamp);
                from.touch(stamp);
            }
        }
        if self.pages.last().is_some_and(|p| p.entities.is_empty()) {
            self.pages.pop();
        }
        moved
    }
}
