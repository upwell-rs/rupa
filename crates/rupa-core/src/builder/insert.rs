//! `INSERT`.

use std::borrow::Borrow;
use std::marker::PhantomData;

use crate::arity::{Arity, Many, Marker, One};
use crate::capability::{CanInsert, Insertable, assert_one_per_column};
use crate::entity::{Entity, Relation};
use crate::exec::Write;
use crate::exec::graph::{Graph, read_ids};
use crate::ir::{ColumnRef, ExprNode, Insert, Statement};
#[cfg(any(feature = "sync", feature = "async"))]
use crate::model::Part;
use crate::query::{AffectedResult, Expect, Query, RowsResult};
use crate::value::Value;

use super::slots;
use super::value::IntoInsertable;

/// Starts an insert into `E`. Requires the table's `insert` capability
/// ([`CanInsert`]). Rows are added with `values`, which takes one value or
/// several ([`IntoInsertable<E>`]): an [`Insertable<E>`] shape, which is an
/// input struct with the columns to set or the entity itself for whole rows,
/// or a model with nested rows.
///
/// `E` is inferred from the values, as in `insert().values(&user)`, unless
/// their type writes to several entities: then name it, `insert::<User>()`.
pub fn insert<E: Relation + CanInsert>() -> InsertBuilder<E> {
    InsertBuilder { _e: PhantomData }
}

/// An insert into `E` without rows yet; add them with
/// [`values`](Self::values).
#[derive(Debug, Clone, Copy)]
#[must_use = "an insert does nothing until it is built into a query and executed"]
pub struct InsertBuilder<E> {
    _e: PhantomData<fn() -> E>,
}

impl<E: Relation> InsertBuilder<E> {
    /// Inserts one value or several, with the rows nested in them if they are
    /// models that write some: `&value`, or a slice, array, `Vec` or iterator
    /// of references ([`IntoInsertable<E>`]).
    ///
    /// [`Insertable<E>`] shapes give [`InsertRows`]: one statement, which
    /// takes more rows and can handle a conflict, and which is refused when
    /// it has no row. Models with nested rows give a [`Write`] of all their
    /// rows or none, which sends nothing without a model.
    ///
    /// What was passed decides what it gives back, at compile time. One value
    /// gives one id or model, and several give a `Vec` in the order of
    /// `values`. A [`Write`] gives the ids of the models' own rows unless a
    /// finisher asks for something else. Both have the finishers
    /// `returning_id`, `returning_model`, `returning_one` (of one value),
    /// `returning_all`, `returning` and `affected`.
    ///
    /// # Panics
    ///
    /// For models with nested rows, executing the write panics if `E`, an
    /// entity written by hand, names no key columns in
    /// [`ID_COLUMNS`](Relation::ID_COLUMNS) and the write gives back ids,
    /// without a model too.
    ///
    /// For a shape, if it does not give one value per column, as its
    /// [`Insertable`] impl must.
    pub fn values<N, V: IntoInsertable<E, N>>(self, values: V) -> V::Insert {
        values.insert()
    }

    /// [`values`](Self::values) of one shape built once: a row of slots `0..`, one per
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
}

/// An insert of values of the same type `V`, so every row has the same
/// columns. `N` says whether it was given [`One`] value or [`Many`], and so
/// whether it gives back one id or model or a `Vec` of them.
#[derive(Debug, Clone)]
#[must_use = "an insert does nothing until it is built into a query and executed"]
pub struct InsertRows<E, V, N = One> {
    pub(super) insert: Insert,
    _p: Marker<E, V, N>,
}

impl<E: Relation, V: Insertable<E>, N> InsertRows<E, V, N> {
    fn new() -> Self {
        Self::from(Insert {
            table: E::TABLE,
            columns: Vec::new(),
            rows: Vec::new(),
            returning: None,
            on_conflict: None,
        })
    }

    fn from(insert: Insert) -> Self {
        Self {
            insert,
            _p: PhantomData,
        }
    }

    /// The insert of `values`.
    pub(super) fn of<'v>(values: impl IntoIterator<Item = &'v V>) -> Self
    where
        V: 'v,
    {
        let mut rows = Self::new();

        for value in values {
            rows.push(value);
        }

        rows
    }

    fn push(&mut self, value: &V) {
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
    }

    /// Adds rows: one more value, or several. The insert is one of
    /// [`Many`] from then on.
    ///
    /// # Panics
    ///
    /// If a value does not give one value per column, as its [`Insertable`]
    /// impl must.
    pub fn values<M>(self, values: impl IntoInsertable<E, M, Value = V>) -> InsertRows<E, V, Many> {
        let mut rows = InsertRows::from(self.insert);

        for value in values.into_values() {
            rows.push(value.borrow());
        }

        rows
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
    /// It is one statement for any number of rows, and no database promises
    /// that it gives them back in the order of the values.
    /// [`returning_id`](Self::returning_id) and
    /// [`returning_model`](Self::returning_model) keep that order.
    ///
    /// Name `R` here (`.returning::<Vec<E>>()`) or in the query's own type:
    /// `query.execute` can't infer it from how its result is used.
    pub fn returning<R: RowsResult<Item = E>>(mut self) -> Query<R> {
        self.insert.returning = Some(E::COLUMNS.iter().map(|c| ColumnRef::new(c.name)).collect());
        Query::new(Statement::Insert(self.insert), R::EXPECT)
    }
}

impl<E: Entity, V: Insertable<E>, N: Arity> InsertRows<E, V, N> {
    /// Returns the id of the inserted row, or a `Vec` of the ids of several
    /// in the order of their values, on every dialect: the ones the database
    /// generated, or the ones the values supplied.
    ///
    /// The result is a [`Write`], run on anything that opens transactions.
    /// For one value it is the insert alone where the dialect has `RETURNING`
    /// or the id is supplied. Several are inserted each on its own, all or
    /// none, because no database promises the order in which one insert gives
    /// its rows back. An insert of no value sends nothing.
    ///
    /// MySQL reads a generated id back with a `SELECT` after the insert, both
    /// in one transaction, and can do so for an identity key only: any
    /// other is refused with [`WriteError::KeyNotReturned`] before anything
    /// is sent.
    ///
    /// MySQL generates an id for a zero supplied for an identity key too,
    /// unless the session's `sql_mode` has `NO_AUTO_VALUE_ON_ZERO`. A zero is
    /// therefore read back, and the id is that of the stored row either way.
    ///
    /// # Panics
    ///
    /// If `E`, an entity written by hand, names no key columns in
    /// [`ID_COLUMNS`](Relation::ID_COLUMNS).
    ///
    /// [`WriteError::KeyNotReturned`]: crate::WriteError::KeyNotReturned
    pub fn returning_id(self) -> Write<N::Of<E::Id>> {
        let Insert { columns, rows, .. } = self.insert;
        let rows = rows
            .into_iter()
            .map(|row| columns.iter().copied().zip(row.into_iter().map(bound)));

        Write::new(Graph::inserting_rows::<E, _>(rows), read_ids::<E, N>)
    }

    /// Returns the whole inserted model as it is stored, or a `Vec` of
    /// several in the order given, read back by key, with their joined and
    /// `#[loaded]` rows and what the database generated. It works on every
    /// dialect, for models that write nothing but their own row, and for the
    /// entity itself.
    ///
    /// The inserts and the read run in one transaction, so a read that fails
    /// undoes the inserts. A model that its own joins leave out, such as one
    /// whose `inner_join` finds no row, can't be read back, nor can one whose
    /// supplied key the database changed without giving it back:
    /// [`WriteError::NotReadBack`](crate::WriteError::NotReadBack). The key
    /// must be known, as for [`returning_id`](Self::returning_id).
    ///
    /// # Panics
    ///
    /// If `E`, an entity written by hand, names no key columns in
    /// [`ID_COLUMNS`](Relation::ID_COLUMNS).
    #[cfg(any(feature = "sync", feature = "async"))]
    pub fn returning_model(self) -> Write<N::Of<V>>
    where
        V: Part<Base = E> + Send,
    {
        self.returning_id().reading_back::<V, N>()
    }

    /// Returns every inserted row (see [`returning`](Self::returning)), in
    /// the order the database gives them back.
    pub fn returning_all(self) -> Query<Vec<E>> {
        self.returning()
    }
}

impl<E: Entity, V: Insertable<E>> InsertRows<E, V> {
    /// Returns the one inserted row (see [`returning`](Self::returning)).
    pub fn returning_one(self) -> Query<E> {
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
