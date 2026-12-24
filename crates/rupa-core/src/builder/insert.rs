//! `INSERT`.

use std::marker::PhantomData;

use crate::capability::{CanInsert, Insertable};
use crate::entity::{Entity, Relation};
use crate::exec::Write;
use crate::exec::graph::{Graph, StoredKey};
use crate::ir::{ColumnRef, ExprNode, Insert, Statement};
use crate::model::InsertModel;
use crate::query::{AffectedResult, Expect, Query, RowsResult};

use super::slots;

/// Starts an insert into `E`. Requires the table's `insert` capability
/// ([`CanInsert`]). Rows are added with values implementing
/// [`Insertable<E>`]: an input struct with the columns to set, or the entity
/// itself for whole rows. A `#[derive(Model)]` model with `insert` is also
/// written by [`model`](InsertBuilder::model), with every nested row that
/// opted in.
pub fn insert<E: Relation + CanInsert>() -> InsertBuilder<E> {
    InsertBuilder { _e: PhantomData }
}

#[derive(Debug, Clone, Copy)]
/// An insert into `E` without rows yet; add them with
/// [`value`](Self::value) or [`values`](Self::values), or write a model
/// with its nested rows with [`model`](Self::model).
#[must_use = "an insert does nothing until it is built into a query and executed"]
pub struct InsertBuilder<E> {
    _e: PhantomData<fn() -> E>,
}

impl<E: Relation> InsertBuilder<E> {
    /// Inserts `value`.
    pub fn value<V: Insertable<E>>(self, value: &V) -> InsertRows<E, V> {
        InsertRows::new().value(value)
    }

    /// [`value`](Self::value) built once: a row of slots `0..`, one per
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

    /// Inserts every value, as one multi-row statement.
    pub fn values<'a, V: Insertable<E> + 'a>(
        self,
        values: impl IntoIterator<Item = &'a V>,
    ) -> InsertRows<E, V> {
        InsertRows::new().values(values)
    }

    /// Inserts `model` with every nested row that opted in, all or nothing,
    /// and gives back the id of the model's own row. A generated id is the
    /// one the database made; an id the application supplied comes back as
    /// it was given.
    ///
    /// Use it for a model whose nested rows are to be written too.
    /// [`value`](Self::value) inserts one row as one statement, which can
    /// still return rows or handle a conflict.
    ///
    /// The result is a [`Write`], run with
    /// [`execute`](crate::exec::Execute::execute). Several statements run in
    /// one transaction. A model that can't be written fails there, before
    /// anything is sent.
    ///
    /// An insert of one statement has no transaction: its row is already
    /// stored when the key it gets back turns out to be `NULL` or not
    /// readable as `E::Id`, so you get an error and the row stays. That takes
    /// an entity that does not match its table.
    pub fn model<M>(self, model: &M) -> Write<E::Id>
    where
        E: Entity,
        E::Id: StoredKey,
        M: InsertModel<E> + ?Sized,
    {
        Write::new(Graph::inserting::<E, _>(model), E::Id::from_key)
    }
}

/// An insert of one or more values of the same type `V`, so every row has
/// the same columns.
#[derive(Debug, Clone)]
pub struct InsertRows<E, V> {
    pub(super) insert: Insert,
    _p: PhantomData<fn() -> (E, V)>,
}

impl<E: Relation, V: Insertable<E>> InsertRows<E, V> {
    fn new() -> Self {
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
    pub fn value(mut self, value: &V) -> Self {
        let row: Vec<ExprNode> = value
            .insert_values()
            .map(|v| ExprNode::Value(v.into_value()))
            .collect();

        if self.insert.rows.is_empty() {
            self.insert.columns = V::INSERT_COLUMNS.to_vec();
        }

        debug_assert_eq!(
            row.len(),
            V::INSERT_COLUMNS.len(),
            "Insertable impls yield one value per column"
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
    /// Returns the one inserted row (see [`returning`](Self::returning)).
    pub fn returning_one(self) -> Query<E> {
        self.returning()
    }

    /// Returns every inserted row (see [`returning`](Self::returning)).
    pub fn returning_all(self) -> Query<Vec<E>> {
        self.returning()
    }
}
