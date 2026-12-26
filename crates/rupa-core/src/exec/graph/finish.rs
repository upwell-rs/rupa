//! The writes that `.values(..)` gives, and what they give back: the
//! finishers of [`Write`].

use super::{Graph, InsertOf, UpdateOf, Write};
use crate::arity::{Arity, Many, in_rows};
use crate::capability::Updatable;
use crate::entity::{Entity, IdValues, Relation};
use crate::error::ResultError;
use crate::model::{NestedInsert, NestedUpdate};
use crate::query::{AffectedResult, Output, RowsResult};
use crate::row::ValueRows;
use crate::value::Value;

impl<E: Entity, M: NestedInsert<E>, N: Arity> Write<N::Of<E::Id>, InsertOf<E, M, N>> {
    /// Inserts every one of `models`, and gives back the ids of their own
    /// rows in the same order.
    pub(crate) fn inserting<'m>(models: impl IntoIterator<Item = &'m M>) -> Self
    where
        M: 'm,
    {
        yielding_ids::<E, N, _>(Graph::inserting_all::<E, M>(models))
    }
}

impl<E: Relation, M: NestedUpdate<E>, N> Write<(), UpdateOf<E, M, N>> {
    /// Updates the row of every one of `models`.
    pub(crate) fn updating<'m>(models: impl IntoIterator<Item = &'m M>) -> Self
    where
        M: 'm,
    {
        Self::new(Graph::updating_all::<E, M>(models), |_| Ok(()))
    }
}

impl<E: Relation, V: Updatable<E>> Write<u64, UpdateOf<E, V, Many>> {
    /// Updates the row of every one of `shapes`, and gives back how many
    /// there were.
    pub(crate) fn updating_shapes<'v>(shapes: impl IntoIterator<Item = &'v V>) -> Self
    where
        V: 'v,
    {
        Self::counting(Graph::updating_shapes::<E, V>(shapes), read_count)
    }

    /// The same write, giving back the count or whether it is above zero.
    #[cfg(any(feature = "sync", feature = "async"))]
    pub(crate) fn matched<T: AffectedResult>(self) -> Write<T> {
        Write::counting(self.graph, read_count)
    }
}

/// The write of `graph` that gives back the ids of its roots, rows of `E`.
fn yielding_ids<E: Entity, N: Arity, W>(graph: Graph) -> Write<N::Of<E::Id>, W> {
    Write::yielding(graph, |graph, _| graph.yield_keys::<E>(), read_ids::<E, N>)
}

/// The id of the one written row that `values` hold, or the ids of several.
pub(crate) fn read_ids<E: Entity, N: Arity>(
    values: Vec<Value>,
) -> Result<N::Of<E::Id>, ResultError> {
    N::read(values, E::ID_COLUMNS.len(), E::Id::from_key)
}

/// The count of written rows as a `T`.
fn read_count<T: AffectedResult>(written: usize) -> Result<T, ResultError> {
    let count = u64::try_from(written).map_err(|_| ResultError::ShapeMismatch)?;

    T::from_output(Output::Affected(count))
}

/// What the insert gives back. The rows are those of the models themselves,
/// in their order; rows nested in them are neither returned nor counted.
///
/// A returned row is the one its insert stored, database-generated values
/// included, which nothing else in the write changes. What a trigger on a
/// nested row does to it afterwards is not in it.
///
/// Where the dialect has `RETURNING`, the insert itself gives the row back.
/// MySQL reads it with a `SELECT` by its key right after, in the same
/// transaction. It can do so for a supplied key or an identity key: any other
/// is refused with
/// [`WriteError::KeyNotReturned`](crate::WriteError::KeyNotReturned) before anything is sent. A
/// zero supplied for an identity key counts as not supplied: MySQL generates
/// an id for it, unless the session's `sql_mode` has
/// `NO_AUTO_VALUE_ON_ZERO`. What is given back is the stored row either way.
impl<E: Entity, M, N: Arity, R> Write<R, InsertOf<E, M, N>> {
    /// Returns the id of the one model's own row, or a `Vec` of those of
    /// several in the order given: the ones the database generated, or the
    /// ones the application supplied. It is what the write gives back unless
    /// another finisher is asked.
    ///
    /// # Panics
    ///
    /// Executing the write panics if `E`, an entity written by hand, names no
    /// key columns in
    /// [`ID_COLUMNS`](crate::entity::Relation::ID_COLUMNS).
    pub fn returning_id(self) -> Write<N::Of<E::Id>> {
        yielding_ids::<E, N, _>(self.graph)
    }

    /// Returns the models' own rows as `E`.
    ///
    /// Name `T` here (`.returning::<Vec<E>>()`) or in the write's own type:
    /// `write.execute` can't infer it from how its result is used. A `T` that
    /// holds another number of rows fails the write as it fails a query, and
    /// what was written is rolled back.
    pub fn returning<T: RowsResult<Item = E>>(self) -> Write<T> {
        Write::yielding(
            self.graph,
            |graph, _| graph.yield_rows::<E>(),
            |values| {
                let mut rows = ValueRows::new(in_rows(values, E::COLUMNS.len()));

                T::from_output(Output::Rows(&mut rows))
            },
        )
    }

    /// Returns every model's own row (see [`returning`](Self::returning)).
    pub fn returning_all(self) -> Write<Vec<E>> {
        self.returning()
    }

    /// Returns how many of the models' own rows were inserted, which is one
    /// per model. Rows nested in them are not counted.
    pub fn affected(self) -> Write<u64> {
        self.counted()
    }

    /// [`affected`](Self::affected), as the count or whether it is above zero.
    pub(crate) fn counted<T: AffectedResult>(self) -> Write<T> {
        Write::counting(self.graph, read_count)
    }
}

impl<E: Entity, M, R> Write<R, InsertOf<E, M>> {
    /// Returns the one model's own row (see [`returning`](Self::returning)).
    pub fn returning_one(self) -> Write<E> {
        self.returning()
    }
}
