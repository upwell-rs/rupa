//! The tables the builder tests write to, and the shapes and models they
//! write.

use super::super::{
    InsertValue, UpdateValue, insert_all_nested, insert_nested, update_all_nested, update_nested,
};
use crate::arity::Many;
use crate::capability::{CanInsert, Insertable, Keyed, Updatable};
use crate::entity::{Entity, FromRow, Relation};
use crate::error::ResultError;
use crate::exec::graph::tests::{Events, Order, Orders, Tokens};
use crate::exec::{InsertOf, UpdateOf, Write};
use crate::ir::SourceId;
use crate::key::{KeyError, KeyWriter};
use crate::model::Handles;
use crate::row::Row;
use crate::value::{Value, ValueRef};

/// Makes each table an entity that can be inserted into, with this id type.
/// Its rows hold nothing.
macro_rules! entities {
    ($($entity:ident: $id:ty = $none:expr),+ $(,)?) => {$(
        impl CanInsert for $entity {}

        impl FromRow for $entity {
            fn from_row(_row: &dyn Row) -> Result<Self, ResultError> {
                Ok(Self)
            }
        }

        impl Entity for $entity {
            type Id = $id;
            type IdRef<'a> = &'a $id;

            fn id(&self) -> &$id {
                const NONE: &$id = &$none;

                NONE
            }

            fn to_values(&self) -> Vec<Value> {
                Vec::new()
            }
        }
    )+};
}

// `Events` breaks the contract of `Entity`: it names no key column.
entities!(Orders: i64 = 0, Tokens: String = String::new(), Events: i64 = 0);

/// A patch of a note whose key identifies no row.
pub(super) struct Refused;

impl Updatable<Orders> for Refused {
    type Key = Keyed<i64>;

    const SET_COLUMNS: &'static [&'static str] = &["note"];

    fn write_key<'k>(&'k self, _key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
        Err(KeyError::Missing)
    }

    fn update_values(&self) -> impl Iterator<Item = Option<ValueRef<'_>>> {
        [Some(ValueRef::Text("gift"))].into_iter()
    }
}

/// An insert and update shape of a note that gives this many values for it.
/// Only one keeps the contract of [`Insertable`] and [`Updatable`].
pub(super) struct Notes(pub(super) usize);

impl Updatable<Orders> for Notes {
    type Key = Keyed<i64>;

    const SET_COLUMNS: &'static [&'static str] = &["note"];

    fn write_key<'k>(&'k self, key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
        key.scalar(&7_i64);

        Ok(())
    }

    fn update_values(&self) -> impl Iterator<Item = Option<ValueRef<'_>>> {
        std::iter::repeat_n(Some(ValueRef::Text("gift")), self.0)
    }
}

impl<E: Relation> Insertable<E> for Notes {
    const INSERT_COLUMNS: &'static [&'static str] = &["note"];

    fn insert_values(&self) -> impl Iterator<Item = ValueRef<'_>> {
        std::iter::repeat_n(ValueRef::Text("gift"), self.0)
    }
}

/// The insert shape of an order's id. Without one it breaks the contract of
/// [`Insertable`]: it gives no value for its column.
pub(super) struct NewOrder(pub(super) Option<i64>);

impl Insertable<Orders> for NewOrder {
    const INSERT_COLUMNS: &'static [&'static str] = &["id"];

    fn insert_values(&self) -> impl Iterator<Item = ValueRef<'_>> {
        self.0.map(ValueRef::I64).into_iter()
    }
}

/// The insert shape of an order whose id the database generates: [`Notes`] of
/// one value, for orders alone, so a statement can tell its entity by it.
pub(super) struct Gift;

impl Insertable<Orders> for Gift {
    const INSERT_COLUMNS: &'static [&'static str] = <Notes as Insertable<Orders>>::INSERT_COLUMNS;

    fn insert_values(&self) -> impl Iterator<Item = ValueRef<'_>> {
        Insertable::<Orders>::insert_values(&Notes(1))
    }
}

impl Handles for Tokens {
    type Fields = ();

    const FIELDS: () = ();

    fn fields(_source: SourceId) {}
}

/// A token is its own insert shape, without the id: a default of the database
/// makes that.
impl Insertable<Tokens> for Tokens {
    const INSERT_COLUMNS: &'static [&'static str] = &["name"];

    fn insert_values(&self) -> impl Iterator<Item = ValueRef<'_>> {
        [ValueRef::Text("a")].into_iter()
    }
}

/// An order is written with its lines, so it is no shape.
impl InsertValue<Orders> for Order {
    type Insert = Write<i64, InsertOf<Orders, Self>>;

    type InsertAll = Write<Vec<i64>, InsertOf<Orders, Self, Many>>;

    fn insert(value: &Self) -> Self::Insert {
        insert_nested(value)
    }

    fn insert_all<'a>(values: impl IntoIterator<Item = &'a Self>) -> Self::InsertAll {
        insert_all_nested(values)
    }
}

impl UpdateValue<Orders> for Order {
    type Update = Write<(), UpdateOf<Orders, Self>>;

    type UpdateAll = Write<(), UpdateOf<Orders, Self, Many>>;

    fn update(value: &Self) -> Self::Update {
        update_nested(value)
    }

    fn update_all<'a>(values: impl IntoIterator<Item = &'a Self>) -> Self::UpdateAll {
        update_all_nested(values)
    }
}
