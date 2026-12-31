//! Queries over the columns the engine copied in.

use crate::Component;
use std::marker::PhantomData;
use valkyrie_core::abi::{ColumnDef, QueryDef, Reader, Writer};
use valkyrie_core::{Result, StableId};

/// What a query takes: `&C`, `&mut C`, `Id`, and tuples of them.
pub trait Data {
    #[doc(hidden)]
    type Store;
    #[doc(hidden)]
    type Item<'a>;
    #[doc(hidden)]
    type Iter<'a>: Iterator<Item = Self::Item<'a>>;
    #[doc(hidden)]
    fn describe(columns: &mut Vec<ColumnDef>);
    #[doc(hidden)]
    fn decode(ids: &[StableId], reader: &mut Reader<'_>) -> Result<Self::Store>;
    #[doc(hidden)]
    fn iter(store: &mut Self::Store) -> Self::Iter<'_>;
    #[doc(hidden)]
    fn encode(store: &Self::Store, writer: &mut Writer);
}

fn column<C: Component>(write: bool) -> ColumnDef {
    let fields = C::FIELDS.iter().map(|&(name, kind)| (name.to_string(), kind)).collect();
    ColumnDef { component: C::NAME.to_string(), fields, write }
}

fn decode_column<C: Component>(rows: usize, reader: &mut Reader<'_>) -> Result<Vec<C>> {
    let mut values = vec![C::default(); rows];
    for (field, &(_, kind)) in C::FIELDS.iter().enumerate() {
        C::take_column(&mut values, field, reader.raw(rows * kind.size())?);
    }
    Ok(values)
}

impl<C: Component> Data for &C {
    type Store = Vec<C>;
    type Item<'a> = &'a C;
    type Iter<'a> = std::slice::Iter<'a, C>;

    fn describe(columns: &mut Vec<ColumnDef>) {
        columns.push(column::<C>(false));
    }

    fn decode(ids: &[StableId], reader: &mut Reader<'_>) -> Result<Vec<C>> {
        decode_column(ids.len(), reader)
    }

    fn iter(store: &mut Vec<C>) -> Self::Iter<'_> {
        store.iter()
    }

    fn encode(_: &Vec<C>, _: &mut Writer) {}
}

impl<C: Component> Data for &mut C {
    type Store = Vec<C>;
    type Item<'a> = &'a mut C;
    type Iter<'a> = std::slice::IterMut<'a, C>;

    fn describe(columns: &mut Vec<ColumnDef>) {
        columns.push(column::<C>(true));
    }

    fn decode(ids: &[StableId], reader: &mut Reader<'_>) -> Result<Vec<C>> {
        decode_column(ids.len(), reader)
    }

    fn iter(store: &mut Vec<C>) -> Self::Iter<'_> {
        store.iter_mut()
    }

    fn encode(store: &Vec<C>, writer: &mut Writer) {
        for (field, &(_, kind)) in C::FIELDS.iter().enumerate() {
            let start = writer.0.len();
            writer.0.resize(start + store.len() * kind.size(), 0);
            C::put_column(store, field, &mut writer.0[start..]);
        }
    }
}

impl Data for StableId {
    type Store = Vec<StableId>;
    type Item<'a> = StableId;
    type Iter<'a> = std::iter::Copied<std::slice::Iter<'a, StableId>>;

    fn describe(_: &mut Vec<ColumnDef>) {}

    fn decode(ids: &[StableId], _: &mut Reader<'_>) -> Result<Vec<StableId>> {
        Ok(ids.to_vec())
    }

    fn iter(store: &mut Vec<StableId>) -> Self::Iter<'_> {
        store.iter().copied()
    }

    fn encode(_: &Vec<StableId>, _: &mut Writer) {}
}

/// Several columns side by side, an entity at a time.
#[doc(hidden)]
pub struct Rows<T>(T);

macro_rules! tuple {
    ($($name:ident $index:tt),+) => {
        impl<$($name: Iterator),+> Iterator for Rows<($($name,)+)> {
            type Item = ($($name::Item,)+);

            fn next(&mut self) -> Option<Self::Item> {
                Some(($(self.0.$index.next()?,)+))
            }
        }

        impl<$($name: Data),+> Data for ($($name,)+) {
            type Store = ($($name::Store,)+);
            type Item<'a> = ($($name::Item<'a>,)+);
            type Iter<'a> = Rows<($($name::Iter<'a>,)+)>;

            fn describe(columns: &mut Vec<ColumnDef>) {
                $($name::describe(columns);)+
            }

            fn decode(ids: &[StableId], reader: &mut Reader<'_>) -> Result<Self::Store> {
                Ok(($($name::decode(ids, reader)?,)+))
            }

            fn iter(store: &mut Self::Store) -> Self::Iter<'_> {
                Rows(($($name::iter(&mut store.$index),)+))
            }

            fn encode(store: &Self::Store, writer: &mut Writer) {
                $($name::encode(&store.$index, writer);)+
            }
        }
    };
}

tuple!(A 0);
tuple!(A 0, B 1);
tuple!(A 0, B 1, C 2);
tuple!(A 0, B 1, C 2, D 3);
tuple!(A 0, B 1, C 2, D 3, E 4);
tuple!(A 0, B 1, C 2, D 3, E 4, F 5);

/// Which entities a query sees: [`With`], [`Without`] and tuples of them.
pub trait Filter {
    #[doc(hidden)]
    fn describe(query: &mut QueryDef);
}

/// Only entities that have `C`.
pub struct With<C>(PhantomData<C>);

/// Only entities that have no `C`.
pub struct Without<C>(PhantomData<C>);

impl Filter for () {
    fn describe(_: &mut QueryDef) {}
}

impl<C: Component> Filter for With<C> {
    fn describe(query: &mut QueryDef) {
        query.with.push(C::NAME.to_string());
    }
}

impl<C: Component> Filter for Without<C> {
    fn describe(query: &mut QueryDef) {
        query.without.push(C::NAME.to_string());
    }
}

macro_rules! filters {
    ($($name:ident),+) => {
        impl<$($name: Filter),+> Filter for ($($name,)+) {
            fn describe(query: &mut QueryDef) {
                $($name::describe(query);)+
            }
        }
    };
}

filters!(A, B);
filters!(A, B, C);
filters!(A, B, C, D);

/// The entities that have the components `D` names and pass the filter `F`. Take it by value
/// or as `&mut` in a `for` loop.
pub struct Query<'q, D: Data, F: Filter = ()> {
    store: &'q mut D::Store,
    rows: usize,
    filter: PhantomData<F>,
}

impl<'q, D: Data, F: Filter> Query<'q, D, F> {
    pub(crate) fn new(store: &'q mut D::Store, rows: usize) -> Self {
        Query { store, rows, filter: PhantomData }
    }

    /// How many entities it sees.
    pub fn len(&self) -> usize {
        self.rows
    }

    /// True when it sees none.
    pub fn is_empty(&self) -> bool {
        self.rows == 0
    }

    /// Every entity, in an order that says nothing: sort by ID where order matters.
    pub fn iter_mut(&mut self) -> D::Iter<'_> {
        D::iter(self.store)
    }
}

impl<'q, D: Data, F: Filter> IntoIterator for Query<'q, D, F> {
    type Item = D::Item<'q>;
    type IntoIter = D::Iter<'q>;

    fn into_iter(self) -> D::Iter<'q> {
        D::iter(self.store)
    }
}

impl<'a, D: Data, F: Filter> IntoIterator for &'a mut Query<'_, D, F> {
    type Item = D::Item<'a>;
    type IntoIter = D::Iter<'a>;

    fn into_iter(self) -> D::Iter<'a> {
        D::iter(self.store)
    }
}
