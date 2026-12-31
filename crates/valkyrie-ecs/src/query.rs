//! Queries hand out whole pages of columns. What a query reads and writes is known from its
//! type, so two writable views of the same data cannot exist.

use crate::component::{Component, ComponentId, Registry, typed, typed_mut, unshare};
use crate::table::{Entity, Slot, Table};
use crate::world::Entities;
use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};
use valkyrie_core::{Error, Result, StableId, ThreadPool};

/// One column a query asks for.
#[derive(Clone, Copy)]
pub(crate) struct Wanted {
    pub component: ComponentId,
    pub write: bool,
    pub optional: bool,
}

/// What a query touches, worked out from its type.
#[derive(Clone, Default)]
pub struct QueryPlan {
    /// In the order of the query's data.
    pub(crate) wanted: Vec<Wanted>,
    pub(crate) with: Vec<ComponentId>,
    pub(crate) without: Vec<ComponentId>,
    pub(crate) changed: Vec<ComponentId>,
}

impl QueryPlan {
    pub(crate) fn of<D: QueryData, F: QueryFilter>(registry: &mut Registry) -> Result<Self> {
        let mut plan = QueryPlan::default();
        D::plan(registry, &mut plan)?;
        F::plan(registry, &mut plan)?;
        for (i, a) in plan.wanted.iter().enumerate() {
            if plan.wanted[i + 1..].iter().any(|b| b.component == a.component && (a.write || b.write)) {
                return Err(Error::new(
                    "ecs.aliasing_query",
                    format!("a query asks twice for `{}` and writes it", registry.info(a.component).name),
                    "ask for each component once",
                ));
            }
        }
        Ok(plan)
    }

    /// Components an entity must have to match.
    pub(crate) fn required(&self) -> impl Iterator<Item = ComponentId> + '_ {
        let data = self.wanted.iter().filter(|w| !w.optional).map(|w| w.component);
        data.chain(self.with.iter().copied()).chain(self.changed.iter().copied())
    }

    fn matches(&self, table: &Table) -> bool {
        self.required().all(|c| table.column_of(c).is_some())
            && self.without.iter().all(|c| table.column_of(*c).is_none())
    }

    /// Every component touched, and whether it is written.
    pub(crate) fn touched(&self) -> impl Iterator<Item = (ComponentId, bool)> + '_ {
        let data = self.wanted.iter().map(|w| (w.component, w.write));
        data.chain(self.changed.iter().map(|c| (*c, false)))
    }

    /// True when no entity can match both queries.
    pub(crate) fn disjoint(&self, other: &QueryPlan) -> bool {
        self.required().any(|c| other.without.contains(&c)) || other.required().any(|c| self.without.contains(&c))
    }
}

/// A column of one page, lent to a query.
pub(crate) enum ColumnRef<'w> {
    Read(&'w Slot),
    Write(&'w mut Slot),
}

/// One page as one query sees it.
pub(crate) struct PageView<'w> {
    table: u32,
    page: u32,
    entities: &'w [Entity],
    pub(crate) ids: &'w [StableId],
    /// In the order of the plan; `None` for an optional component the table lacks.
    pub(crate) columns: Vec<Option<ColumnRef<'w>>>,
}

/// One query and the stamp its `Changed` filters compare with.
pub(crate) struct Request<'p> {
    pub plan: &'p QueryPlan,
    pub since: u64,
}

/// Splits the tables between queries. No two queries in `requests` may write what another of
/// them reads or writes in the same table: the scheduler and the query constructor check that.
pub(crate) fn distribute<'w>(tables: &'w mut [Table], requests: &[Request<'_>]) -> Vec<Vec<PageView<'w>>> {
    let mut views: Vec<Vec<PageView<'w>>> = requests.iter().map(|_| Vec::new()).collect();
    for (table_index, table) in tables.iter_mut().enumerate() {
        let matching: Vec<usize> = (0..requests.len()).filter(|r| requests[*r].plan.matches(table)).collect();
        if matching.is_empty() {
            continue;
        }
        let components = &table.components;
        for (page_index, page) in table.pages.iter_mut().enumerate() {
            // Look at the change stamps before any column is lent out.
            let taking: Vec<usize> = matching
                .iter()
                .copied()
                .filter(|r| {
                    requests[*r].plan.changed.iter().all(|c| {
                        let column = components.binary_search(c).expect("a changed filter is required");
                        page.slots[column].changed > requests[*r].since
                    })
                })
                .collect();
            if taking.is_empty() {
                continue;
            }
            let entities: &'w [Entity] = &page.entities;
            let ids: &'w [StableId] = &page.ids;
            let mut lent: Vec<Vec<Option<ColumnRef<'w>>>> =
                taking.iter().map(|r| requests[*r].plan.wanted.iter().map(|_| None).collect()).collect();
            for (column, slot) in page.slots.iter_mut().enumerate() {
                let component = components[column];
                let mut askers = taking.iter().enumerate().flat_map(|(n, r)| {
                    let wanted = &requests[*r].plan.wanted;
                    wanted
                        .iter()
                        .enumerate()
                        .filter(|(_, w)| w.component == component)
                        .map(move |(i, w)| (n, i, w.write))
                });
                if let Some((n, i, _)) = askers.clone().find(|a| a.2) {
                    lent[n][i] = Some(ColumnRef::Write(slot));
                } else {
                    let shared: &'w Slot = slot;
                    for (n, i, _) in &mut askers {
                        lent[n][i] = Some(ColumnRef::Read(shared));
                    }
                }
            }
            for (r, columns) in taking.iter().zip(lent) {
                views[*r].push(PageView { table: table_index as u32, page: page_index as u32, entities, ids, columns });
            }
        }
    }
    views
}

/// The columns of one page, taken in the order of the query's data.
pub struct Columns<'a, 'w> {
    entities: &'w [Entity],
    ids: &'w [StableId],
    columns: std::slice::IterMut<'a, Option<ColumnRef<'w>>>,
    stamp: u64,
}

impl<'a, 'w> Columns<'a, 'w> {
    fn next(&mut self) -> Option<&'a mut ColumnRef<'w>> {
        self.columns.next().expect("one column for each part of the plan").as_mut()
    }
}

/// What a query reads and writes: `&C`, `&mut C`, `Option<&C>`, `Option<&mut C>`, [`Entity`],
/// `StableId`, and tuples of them.
pub trait QueryData {
    /// What one page gives.
    type Page<'a>: Send;
    #[doc(hidden)]
    fn plan(registry: &mut Registry, plan: &mut QueryPlan) -> Result<()>;
    #[doc(hidden)]
    fn page<'a, 'w: 'a>(columns: &mut Columns<'a, 'w>) -> Self::Page<'a>;
}

fn want<C: Component>(registry: &mut Registry, plan: &mut QueryPlan, write: bool, optional: bool) -> Result<()> {
    plan.wanted.push(Wanted { component: registry.register::<C>()?, write, optional });
    Ok(())
}

fn read_slice<'a, C: Component>(column: &'a ColumnRef<'_>) -> &'a [C] {
    let slot: &Slot = match column {
        ColumnRef::Read(slot) => slot,
        ColumnRef::Write(slot) => slot,
    };
    typed::<C>(&*slot.data)
}

fn write_page<'a, C: Component>(column: &'a mut ColumnRef<'_>, stamp: u64) -> PageMut<'a, C> {
    match column {
        ColumnRef::Write(slot) => PageMut { state: MutState::Untouched(Some(slot)), stamp },
        ColumnRef::Read(_) => unreachable!("a written column is lent for writing"),
    }
}

impl<C: Component> QueryData for &C {
    type Page<'a> = &'a [C];

    fn plan(registry: &mut Registry, plan: &mut QueryPlan) -> Result<()> {
        want::<C>(registry, plan, false, false)
    }

    fn page<'a, 'w: 'a>(columns: &mut Columns<'a, 'w>) -> Self::Page<'a> {
        read_slice(columns.next().expect("a required column"))
    }
}

impl<C: Component> QueryData for &mut C {
    type Page<'a> = PageMut<'a, C>;

    fn plan(registry: &mut Registry, plan: &mut QueryPlan) -> Result<()> {
        want::<C>(registry, plan, true, false)
    }

    fn page<'a, 'w: 'a>(columns: &mut Columns<'a, 'w>) -> Self::Page<'a> {
        let stamp = columns.stamp;
        write_page(columns.next().expect("a required column"), stamp)
    }
}

impl<C: Component> QueryData for Option<&C> {
    type Page<'a> = Option<&'a [C]>;

    fn plan(registry: &mut Registry, plan: &mut QueryPlan) -> Result<()> {
        want::<C>(registry, plan, false, true)
    }

    fn page<'a, 'w: 'a>(columns: &mut Columns<'a, 'w>) -> Self::Page<'a> {
        columns.next().map(|c| read_slice(c))
    }
}

impl<C: Component> QueryData for Option<&mut C> {
    type Page<'a> = Option<PageMut<'a, C>>;

    fn plan(registry: &mut Registry, plan: &mut QueryPlan) -> Result<()> {
        want::<C>(registry, plan, true, true)
    }

    fn page<'a, 'w: 'a>(columns: &mut Columns<'a, 'w>) -> Self::Page<'a> {
        let stamp = columns.stamp;
        columns.next().map(|c| write_page(c, stamp))
    }
}

impl QueryData for Entity {
    type Page<'a> = &'a [Entity];

    fn plan(_: &mut Registry, _: &mut QueryPlan) -> Result<()> {
        Ok(())
    }

    fn page<'a, 'w: 'a>(columns: &mut Columns<'a, 'w>) -> Self::Page<'a> {
        columns.entities
    }
}

impl QueryData for StableId {
    type Page<'a> = &'a [StableId];

    fn plan(_: &mut Registry, _: &mut QueryPlan) -> Result<()> {
        Ok(())
    }

    fn page<'a, 'w: 'a>(columns: &mut Columns<'a, 'w>) -> Self::Page<'a> {
        columns.ids
    }
}

macro_rules! data_tuple {
    ($($name:ident),+) => {
        impl<$($name: QueryData),+> QueryData for ($($name,)+) {
            type Page<'a> = ($($name::Page<'a>,)+);

            fn plan(registry: &mut Registry, plan: &mut QueryPlan) -> Result<()> {
                $($name::plan(registry, plan)?;)+
                Ok(())
            }

            fn page<'a, 'w: 'a>(columns: &mut Columns<'a, 'w>) -> Self::Page<'a> {
                ($($name::page(columns),)+)
            }
        }
    };
}

data_tuple!(A);
data_tuple!(A, B);
data_tuple!(A, B, C);
data_tuple!(A, B, C, D);
data_tuple!(A, B, C, D, E);
data_tuple!(A, B, C, D, E, F);
data_tuple!(A, B, C, D, E, F, G);
data_tuple!(A, B, C, D, E, F, G, H);
data_tuple!(A, B, C, D, E, F, G, H, I);
data_tuple!(A, B, C, D, E, F, G, H, I, J);

/// Which entities a query sees: [`With`], [`Without`], [`Changed`] and tuples of them.
pub trait QueryFilter {
    #[doc(hidden)]
    fn plan(registry: &mut Registry, plan: &mut QueryPlan) -> Result<()>;
}

/// Only entities that have `C`.
pub struct With<C>(PhantomData<C>);

/// Only entities that lack `C`.
pub struct Without<C>(PhantomData<C>);

/// Only pages where `C` was written since this system last ran. It works on whole pages, so it
/// may include rows that did not change: use it only to skip work whose result would be the
/// same again.
///
/// It does not report what is gone: a deleted entity or a removed component leaves nothing to
/// visit. Compare [`Query::len`] or keep your own list when that matters.
pub struct Changed<C>(PhantomData<C>);

impl<C: Component> QueryFilter for With<C> {
    fn plan(registry: &mut Registry, plan: &mut QueryPlan) -> Result<()> {
        plan.with.push(registry.register::<C>()?);
        Ok(())
    }
}

impl<C: Component> QueryFilter for Without<C> {
    fn plan(registry: &mut Registry, plan: &mut QueryPlan) -> Result<()> {
        plan.without.push(registry.register::<C>()?);
        Ok(())
    }
}

impl<C: Component> QueryFilter for Changed<C> {
    fn plan(registry: &mut Registry, plan: &mut QueryPlan) -> Result<()> {
        plan.changed.push(registry.register::<C>()?);
        Ok(())
    }
}

macro_rules! filter_tuple {
    ($($name:ident),*) => {
        impl<$($name: QueryFilter),*> QueryFilter for ($($name,)*) {
            #[allow(unused_variables)]
            fn plan(registry: &mut Registry, plan: &mut QueryPlan) -> Result<()> {
                $($name::plan(registry, plan)?;)*
                Ok(())
            }
        }
    };
}

filter_tuple!();
filter_tuple!(A);
filter_tuple!(A, B);
filter_tuple!(A, B, C);
filter_tuple!(A, B, C, D);

enum MutState<'a, C> {
    Untouched(Option<&'a mut Slot>),
    Writing(&'a mut [C]),
}

/// A column of one page that may be written. It reads like a slice. The first time it is used
/// mutably, the page is marked as changed and copied if a snapshot shares it.
pub struct PageMut<'a, C: Component> {
    state: MutState<'a, C>,
    stamp: u64,
}

impl<C: Component> Deref for PageMut<'_, C> {
    type Target = [C];

    fn deref(&self) -> &[C] {
        match &self.state {
            MutState::Untouched(slot) => typed::<C>(&*slot.as_ref().expect("present until written").data),
            MutState::Writing(values) => values,
        }
    }
}

impl<C: Component> DerefMut for PageMut<'_, C> {
    fn deref_mut(&mut self) -> &mut [C] {
        if let MutState::Untouched(slot) = &mut self.state {
            let slot = slot.take().expect("present until written");
            slot.touch(self.stamp);
            self.state = MutState::Writing(typed_mut::<C>(unshare(&mut slot.data)));
        }
        match &mut self.state {
            MutState::Writing(values) => values,
            MutState::Untouched(_) => unreachable!("made writable above"),
        }
    }
}

/// The pages of every entity that matches, in a fixed order: tables in the order they were
/// made, then pages. Get one from [`crate::World::query`] or as a parameter of a system.
///
/// ```
/// use valkyrie_ecs::{Component, With, World};
///
/// /// Where it is.
/// #[derive(Component, Clone, Copy, Default)]
/// struct Position {
///     /// Metres east.
///     #[field(units = "m")]
///     x: f32,
/// }
///
/// /// How fast it goes.
/// #[derive(Component, Clone, Copy, Default)]
/// struct Speed {
///     /// Metres per second east.
///     #[field(units = "m/s")]
///     x: f32,
/// }
///
/// let mut world = World::new(1);
/// world.spawn((Position { x: 0.0 }, Speed { x: 2.0 }))?;
/// let mut moving = world.query::<(&mut Position, &Speed)>()?;
/// moving.for_each_page(|(mut positions, speeds)| {
///     for (position, speed) in positions.iter_mut().zip(speeds) {
///         position.x += speed.x;
///     }
/// });
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
///
/// # Row order
///
/// Rows come in an order that depends on what was created, deleted and changed before, so two
/// equal worlds may visit them differently. A result must not depend on it: take random numbers
/// for an entity from its ID and the tick (`mix64`), not from a stream in row order; add up
/// floating point numbers in an order of their own; and break ties by `StableId`.
///
/// A column cannot be kept beyond the call that lends it:
///
/// ```compile_fail
/// # use valkyrie_ecs::{Component, World};
/// # /// Where it is.
/// # #[derive(Component, Clone, Copy, Default)]
/// # struct Position { /// Metres.
/// #     #[field(units = "m")] x: f32 }
/// let mut world = World::new(1);
/// let mut query = world.query::<&Position>()?;
/// let mut kept: &[Position] = &[];
/// query.for_each_page(|page| kept = page);
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
///
/// Nor can a second query be made while one is alive:
///
/// ```compile_fail
/// # use valkyrie_ecs::{Component, World};
/// # /// Where it is.
/// # #[derive(Component, Clone, Copy, Default)]
/// # struct Position { /// Metres.
/// #     #[field(units = "m")] x: f32 }
/// let mut world = World::new(1);
/// let mut first = world.query::<&mut Position>()?;
/// let mut second = world.query::<&mut Position>()?;
/// first.for_each_page(|_| ());
/// second.for_each_page(|_| ());
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
///
/// And a column asked for reading cannot be written:
///
/// ```compile_fail
/// # use valkyrie_ecs::{Component, World};
/// # /// Where it is.
/// # #[derive(Component, Clone, Copy, Default)]
/// # struct Position { /// Metres.
/// #     #[field(units = "m")] x: f32 }
/// let mut world = World::new(1);
/// let mut query = world.query::<&Position>()?;
/// query.for_each_page(|page| page[0].x = 1.0);
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub struct Query<'w, D: QueryData, F: QueryFilter = ()> {
    views: Vec<PageView<'w>>,
    entities: &'w Entities,
    pool: &'w ThreadPool,
    stamp: u64,
    marker: PhantomData<fn() -> (D, F)>,
}

fn columns<'a, 'w>(view: &'a mut PageView<'w>, stamp: u64) -> Columns<'a, 'w> {
    Columns { entities: view.entities, ids: view.ids, columns: view.columns.iter_mut(), stamp }
}

impl<'w, D: QueryData, F: QueryFilter> Query<'w, D, F> {
    pub(crate) fn new(views: Vec<PageView<'w>>, entities: &'w Entities, pool: &'w ThreadPool, stamp: u64) -> Self {
        Query { views, entities, pool, stamp, marker: PhantomData }
    }

    /// How many entities match.
    pub fn len(&self) -> usize {
        self.views.iter().map(|v| v.entities.len()).sum()
    }

    /// True when none matches.
    pub fn is_empty(&self) -> bool {
        self.views.is_empty()
    }

    /// Runs `work` on each page in order.
    pub fn for_each_page(&mut self, mut work: impl FnMut(D::Page<'_>)) {
        for view in &mut self.views {
            work(D::page(&mut columns(view, self.stamp)));
        }
    }

    /// Runs `work` on the pages on the thread pool. `work` must only write the page it is given.
    pub fn par_for_each_page(&mut self, work: impl Fn(D::Page<'_>) + Send + Sync) {
        let stamp = self.stamp;
        let pages: Vec<&mut PageView<'w>> = self.views.iter_mut().collect();
        self.pool.for_each(pages, |view| work(D::page(&mut columns(view, stamp))));
    }

    /// Like [`Query::par_for_each_page`], returning one result per page in page order, however
    /// the threads ran.
    pub fn par_map_pages<R: Send>(&mut self, work: impl Fn(D::Page<'_>) -> R + Send + Sync) -> Vec<R> {
        let stamp = self.stamp;
        let pages: Vec<&mut PageView<'w>> = self.views.iter_mut().collect();
        self.pool.map(pages, |view| work(D::page(&mut columns(view, stamp))))
    }

    /// The page that holds `entity` and its row in it, when the entity matches.
    pub fn get(&mut self, entity: Entity) -> Option<(D::Page<'_>, usize)> {
        let at = self.entities.location(entity)?;
        let index = self.views.binary_search_by_key(&(at.table, at.page), |v| (v.table, v.page)).ok()?;
        let stamp = self.stamp;
        Some((D::page(&mut columns(&mut self.views[index], stamp)), at.row as usize))
    }
}
