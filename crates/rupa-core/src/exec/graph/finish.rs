//! What an insert of models with nested rows gives back: the finishers of
//! [`Write`].

use super::{Graph, InsertOf, Write};
use crate::entity::{Entity, IdValues};
use crate::error::{ResultError, WriteError};
use crate::model::NestedInsert;
use crate::query::{AffectedResult, Output, RowsResult};
use crate::row::ValueRows;
use crate::value::Value;

impl<E: Entity, M: NestedInsert<E>> Write<E::Id, InsertOf<E, M>> {
    /// Inserts `model`, and gives back the id of its own row.
    pub(crate) fn inserting(model: &M) -> Self {
        let graph = Graph::inserting_all::<E, M>([model]);

        Self::yielding(graph, |graph, _| graph.yield_keys::<E>(), E::Id::from_key)
    }
}

impl<E: Entity, M: NestedInsert<E>> Write<Vec<E::Id>, InsertOf<E, M>> {
    /// Inserts every one of `models`, and gives back the ids of their own
    /// rows in the same order.
    pub(crate) fn inserting_all<'m>(models: impl IntoIterator<Item = &'m M>) -> Self
    where
        M: 'm,
    {
        let graph = Graph::inserting_all::<E, M>(models);

        Self::yielding(
            graph,
            |graph, _| graph.yield_keys::<E>(),
            |values| {
                let keys = in_rows(values, E::ID_COLUMNS.len());

                keys.into_iter().map(E::Id::from_key).collect()
            },
        )
    }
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
/// is refused with [`WriteError::KeyNotReturned`] before anything is sent. A
/// zero supplied for an identity key counts as not supplied: MySQL generates
/// an id for it, unless the session's `sql_mode` has
/// `NO_AUTO_VALUE_ON_ZERO`. What is given back is the stored row either way.
impl<E: Entity, M, R> Write<R, InsertOf<E, M>> {
    /// Returns the id of the one model's own row: the one the database
    /// generated, or the one the application supplied. An insert of no model,
    /// or of several, is refused with [`WriteError::NotOneRow`] before
    /// anything is sent.
    ///
    /// # Panics
    ///
    /// Executing the write of one model panics if `E`, an entity written by
    /// hand, names no key columns in
    /// [`ID_COLUMNS`](crate::entity::Relation::ID_COLUMNS).
    pub fn returning_id(self) -> Write<E::Id> {
        let yields = |graph: &mut Graph, _| match graph.roots() {
            1 => graph.yield_keys::<E>(),
            rows => graph.refuse(
                WriteError::NotOneRow {
                    table: E::TABLE,
                    rows,
                }
                .into(),
            ),
        };

        Write::yielding(self.graph, yields, E::Id::from_key)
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

    /// Returns the one model's own row (see [`returning`](Self::returning)).
    pub fn returning_one(self) -> Write<E> {
        self.returning()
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
        Write::yielding(
            self.graph,
            |graph, _| graph.yield_count(),
            |values| match values.as_slice() {
                [Value::I64(count)] => {
                    let count = u64::try_from(*count).map_err(|_| ResultError::ShapeMismatch)?;

                    T::from_output(Output::Affected(count))
                }
                _ => Err(ResultError::ShapeMismatch),
            },
        )
    }
}

/// `values` as rows of `width` columns.
pub(super) fn in_rows(values: Vec<Value>, width: usize) -> Vec<Vec<Value>> {
    let mut rows = Vec::with_capacity(values.len() / width);
    let mut values = values.into_iter();

    while values.len() > 0 {
        rows.push(values.by_ref().take(width).collect());
    }

    rows
}
