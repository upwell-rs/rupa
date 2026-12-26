//! `INSERT`.

use std::marker::PhantomData;

use crate::capability::{CanInsert, Insertable, assert_one_per_column};
use crate::entity::{Entity, IdValues, Relation};
use crate::error::WriteError;
use crate::exec::Write;
use crate::exec::graph::Graph;
use crate::ir::{ColumnRef, ExprNode, Insert, Statement};
#[cfg(any(feature = "sync", feature = "async"))]
use crate::model::Part;
use crate::query::{AffectedResult, Expect, Query, RowsResult};
use crate::value::Value;

use super::slots;
use super::value::InsertValue;

/// Starts an insert into `E`. Requires the table's `insert` capability
/// ([`CanInsert`]). Rows are added with [`InsertValue<E>`] values: an
/// [`Insertable<E>`] shape, which is an input struct with the columns to set
/// or the entity itself for whole rows, or a model with nested rows.
pub fn insert<E: Relation + CanInsert>() -> InsertBuilder<E> {
    InsertBuilder { _e: PhantomData }
}

#[derive(Debug, Clone, Copy)]
/// An insert into `E` without rows yet; add them with
/// [`value`](Self::value) or [`values`](Self::values).
#[must_use = "an insert does nothing until it is built into a query and executed"]
pub struct InsertBuilder<E> {
    _e: PhantomData<fn() -> E>,
}

impl<E: Relation> InsertBuilder<E> {
    /// Inserts `value`, with the rows nested in it if it is a model that
    /// writes some.
    ///
    /// An [`Insertable<E>`] shape gives [`InsertRows`]: one statement, which
    /// takes more rows and can handle a conflict. A model with nested rows
    /// gives a [`Write`] of all its rows or none, which gives back the id of
    /// the model's own row unless one of its finishers asks for something
    /// else. Both have the finishers `returning_id`, `returning_one`,
    /// `returning_all`, `returning`, `affected` and, for a model,
    /// `returning_model`.
    ///
    /// # Panics
    ///
    /// For a model with nested rows, executing the write panics if `E`, an
    /// entity written by hand, names no key columns in
    /// [`ID_COLUMNS`](Relation::ID_COLUMNS) and the write gives back an id.
    pub fn value<V: InsertValue<E>>(self, value: &V) -> V::Insert {
        V::insert(value)
    }

    /// [`value`](Self::value) of a shape built once: a row of slots `0..`, one per
    /// column of `V`, which a call binds to the value's
    /// ([`insert_row`](crate::capability::insert_row)). Not public API.
    #[doc(hidden)]
    pub fn value_slots<V: Insertable<E>>(self) -> InsertRows<E, V> {
        let mut rows = InsertRows::new();

        rows.insert.columns = V::INSERT_COLUMNS.to_vec();
        rows.insert
            .rows
            .push(slots(0, V::INSERT_COLUMNS.len()).collect());
        rows
    }

    /// Inserts every value, with the rows nested in them.
    ///
    /// [`Insertable<E>`] shapes give [`InsertRows`]: one multi-row statement,
    /// refused when there is no value. Models with nested rows give a
    /// [`Write`] in one transaction, which gives back the ids of their own
    /// rows in the order of `values` unless a finisher asks for something
    /// else. Without a model it sends nothing.
    ///
    /// # Panics
    ///
    /// For models with nested rows, executing the write panics if `E`, an
    /// entity written by hand, names no key columns in
    /// [`ID_COLUMNS`](Relation::ID_COLUMNS) and the write gives back ids,
    /// without a model too.
    pub fn values<'a, V: InsertValue<E> + 'a>(
        self,
        values: impl IntoIterator<Item = &'a V>,
    ) -> V::InsertAll {
        V::insert_all(values)
    }
}

/// An insert of one or more values of the same type `V`, so every row has
/// the same columns.
#[derive(Debug, Clone)]
#[must_use = "an insert does nothing until it is built into a query and executed"]
pub struct InsertRows<E, V> {
    pub(super) insert: Insert,
    _p: PhantomData<fn() -> (E, V)>,
}

impl<E: Relation, V: Insertable<E>> InsertRows<E, V> {
    pub(super) fn new() -> Self {
        Self {
            insert: Insert {
                table: E::TABLE,
                columns: Vec::new(),
                rows: Vec::new(),
                returning: None,
                on_conflict: None,
            },
            _p: PhantomData,
        }
    }

    /// Adds a row.
    ///
    /// # Panics
    ///
    /// If `value` does not give one value per column, as its [`Insertable`]
    /// impl must.
    pub fn value(mut self, value: &V) -> Self {
        let row: Vec<ExprNode> = value
            .insert_values()
            .map(|v| ExprNode::Value(v.into_value()))
            .collect();

        if self.insert.rows.is_empty() {
            self.insert.columns = V::INSERT_COLUMNS.to_vec();
        }

        assert_one_per_column(
            row.len(),
            V::INSERT_COLUMNS,
            "Insertable::insert_values",
            "INSERT_COLUMNS",
        );

        self.insert.rows.push(row);
        self
    }

    /// Adds rows.
    pub fn values<'a>(self, values: impl IntoIterator<Item = &'a V>) -> Self
    where
        V: 'a,
    {
        values.into_iter().fold(self, Self::value)
    }

    /// Finishes as an affected-row result (`u64` or `bool`).
    ///
    /// Name `R` here (`.build::<u64>()`) or in the query's own type:
    /// `query.execute` can't infer it from how its result is used.
    pub fn build<R: AffectedResult>(self) -> Query<R> {
        Query::new(Statement::Insert(self.insert), Expect::Affected)
    }

    /// Finishes, returning the number of inserted rows.
    pub fn affected(self) -> Query<u64> {
        self.build()
    }

    /// Returns the inserted rows as `E`, including database-generated values.
    /// Requires a dialect with `RETURNING`; others fail when rendered.
    ///
    /// Name `R` here (`.returning::<Vec<E>>()`) or in the query's own type:
    /// `query.execute` can't infer it from how its result is used.
    pub fn returning<R: RowsResult<Item = E>>(mut self) -> Query<R> {
        self.insert.returning = Some(E::COLUMNS.iter().map(|c| ColumnRef::new(c.name)).collect());
        Query::new(Statement::Insert(self.insert), R::EXPECT)
    }
}

impl<E: Entity, V: Insertable<E>> InsertRows<E, V> {
    /// Returns the id of the one inserted row, on every dialect: the one the
    /// database generated, or the one the value supplied.
    ///
    /// The result is a [`Write`], run on anything that opens transactions.
    /// It is the insert alone where the dialect has `RETURNING` or the id is
    /// supplied. MySQL reads a generated id back with a `SELECT` after it,
    /// both in one transaction, and can do so for an identity key only: any
    /// other is refused with [`WriteError::KeyNotReturned`] before anything
    /// is sent.
    ///
    /// MySQL generates an id for a zero supplied for an identity key too,
    /// unless the session's `sql_mode` has `NO_AUTO_VALUE_ON_ZERO`. A zero is
    /// therefore read back, and the id is that of the stored row either way.
    ///
    /// An insert of no row, or of several, is refused with
    /// [`WriteError::NotOneRow`] before anything is sent. For the ids of
    /// several rows, insert each on its own, or use
    /// [`returning_all`](Self::returning_all) where the dialect has it.
    ///
    /// # Panics
    ///
    /// If `E`, an entity written by hand, names no key columns in
    /// [`ID_COLUMNS`](Relation::ID_COLUMNS).
    pub fn returning_id(self) -> Write<E::Id> {
        let Insert { columns, rows, .. } = self.insert;
        let graph = match <[Vec<ExprNode>; 1]>::try_from(rows) {
            Ok([row]) => {
                Graph::inserting_row::<E>(columns.into_iter().zip(row.into_iter().map(bound)))
            }
            Err(rows) => Graph::failing(
                WriteError::NotOneRow {
                    table: E::TABLE,
                    rows: rows.len(),
                }
                .into(),
            ),
        };

        Write::new(graph, E::Id::from_key)
    }

    /// Returns the whole of the one inserted model as it is stored, read back
    /// by its key, with its joined and `#[loaded]` rows and what the database
    /// generated. It works on every dialect, for a model that writes nothing
    /// but its own row, and for the entity itself.
    ///
    /// The insert and the read run in one transaction, so a read that fails
    /// undoes the insert. A model that its own joins leave out, such as one
    /// whose `inner_join` finds no row, can't be read back, nor can one whose
    /// supplied key the database changed without giving it back:
    /// [`WriteError::NotReadBack`]. The key must be known, as for
    /// [`returning_id`](Self::returning_id), and an insert of no row, or of
    /// several, is refused with [`WriteError::NotOneRow`] in the same way.
    ///
    /// # Panics
    ///
    /// If `E`, an entity written by hand, names no key columns in
    /// [`ID_COLUMNS`](Relation::ID_COLUMNS).
    #[cfg(any(feature = "sync", feature = "async"))]
    pub fn returning_model(self) -> Write<V>
    where
        V: Part<Base = E> + Send,
    {
        self.returning_id().reading_back()
    }

    /// Returns the one inserted row (see [`returning`](Self::returning)).
    pub fn returning_one(self) -> Query<E> {
        self.returning()
    }

    /// Returns every inserted row (see [`returning`](Self::returning)).
    pub fn returning_all(self) -> Query<Vec<E>> {
        self.returning()
    }
}

/// The value of `node` in a row of [`InsertRows`]. Only
/// [`value_slots`](InsertBuilder::value_slots) makes a row of something else,
/// for a statement built once, which has no value to insert yet.
fn bound(node: ExprNode) -> Value {
    match node {
        ExprNode::Value(value) => value,
        node => panic!("expected a value to insert, not {node:?}"),
    }
}
