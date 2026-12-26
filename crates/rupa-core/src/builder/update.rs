//! `UPDATE`.

use std::marker::PhantomData;

use crate::capability::{CanUpdateColumns, RowKey, Updatable, shape_key};
use crate::column::__private::with_values;
use crate::column::{Column, SetExpr, SetValue};
use crate::entity::Relation;
use crate::expr::IntoExpr;
use crate::ir::{ExprNode, Statement, Update};
use crate::key::{KeyError, KeyRefs};
use crate::query::{AffectedResult, Expect, Query};
use crate::scope::Within;

use super::value::IntoUpdatable;
use super::{and_filter, keyed_filter, slot_filter, slots};

/// Starts an update of `E` rows, an entity or a `rupa::table!` relation:
/// with [`values`](UpdateBuilder::values), the rows that one value or several
/// identify ([`IntoUpdatable<E>`]), or with `apply` (an [`Updatable<E>`]
/// shape), `set` and `set_expr` (the table's `update_columns` capability),
/// restricted by `filter`.
///
/// `E` is inferred from the values, as in `update().values(&user)`, unless
/// their type writes to several entities: then name it, `update::<User>()`.
pub fn update<E: Relation>() -> UpdateBuilder<E, Fresh> {
    UpdateBuilder::new()
}

/// An update that holds nothing yet, as [`update`] starts it: it still takes
/// [`values`](UpdateBuilder::values).
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub enum Fresh {}

/// An update that holds assignments or a filter. It has no `values`: a model
/// with nested rows, or several values, alone say what is written, and one
/// value comes before what is added to it, as in
/// `update::<E>().values(&value).filter(..)`.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub enum Started {}

/// An update being built, of assignments and a filter. `S` is [`Fresh`]
/// until it holds any.
#[derive(Debug, Clone)]
#[must_use = "an update does nothing until it is built into a query and executed"]
pub struct UpdateBuilder<E, S = Started> {
    update: Update,
    refused: Option<KeyError>,
    _p: PhantomData<fn() -> (E, S)>,
}

impl<E: Relation> UpdateBuilder<E, Fresh> {
    /// Updates the row or rows that one value or several identify: `&value`,
    /// or a slice, array, `Vec` or iterator of references
    /// ([`IntoUpdatable<E>`]).
    ///
    /// One [`Updatable<E>`] shape with a key (a full entity, or a patch with
    /// an id) gives an [`UpdateBuilder`], to take further assignments and
    /// filters and to count the rows it matched. A key that cannot identify a
    /// row (a hand-written [`Updatable::write_key`] refusing it) makes the
    /// query fail with [`ResultError::Key`](crate::ResultError::Key) before it
    /// runs, so nothing is updated.
    ///
    /// Several shapes give a [`Write`](crate::Write) of all of them or none,
    /// one statement for each, in order. It gives back how many rows they
    /// matched: as for one, a value whose row does not exist is no error, and
    /// counts for nothing. One that sets no column counts if its row exists.
    ///
    /// Models with nested rows, one or several, give a
    /// [`Write`](crate::Write) of all their rows or none. A row that does not
    /// exist is [`WriteError::NotFound`](crate::WriteError::NotFound).
    /// `returning_model` asks it for the model or models as they are stored
    /// then; an update of shapes can't give that back.
    ///
    /// In a [`Write`](crate::Write), a value whose key is `None` is
    /// [`WriteError::NoKey`](crate::WriteError::NoKey), and one without values
    /// sends nothing.
    ///
    /// # Panics
    ///
    /// If a shape does not give one value per column, as its [`Updatable`]
    /// impl must.
    pub fn values<N, V: IntoUpdatable<E, N>>(self, values: V) -> V::Update {
        values.update()
    }

    /// [`values`](Self::values) of one shape built once: each column of `V`
    /// set to slot `n`, in order, then the id columns equal to the slots
    /// after, which a call binds to the value's assignments and key
    /// ([`update_row`](crate::capability::update_row)). Not public API.
    #[doc(hidden)]
    pub fn value_slots<V: Updatable<E>>(self) -> UpdateBuilder<E>
    where
        V::Key: RowKey,
    {
        let set = V::SET_COLUMNS.len();
        let mut started = self.started();

        started
            .update
            .set
            .extend(V::SET_COLUMNS.iter().copied().zip(slots(0, set)));
        started.update.filter = Some(slot_filter::<E>(set));
        started
    }
}

impl<E: Relation> UpdateBuilder<E> {
    /// The update of the row that `value` identifies.
    pub(super) fn of<V: Updatable<E>>(value: &V) -> Self
    where
        V::Key: RowKey,
    {
        let (filter, refused) = keyed_filter(
            E::ID_COLUMNS,
            shape_key::<E, V>(value).map(KeyRefs::into_owned),
        );
        let mut started = Self::new();

        started.push_values(value);
        started.update.filter = Some(filter);
        started.refused = refused;
        started
    }

    fn push_values<V: Updatable<E>>(&mut self, value: &V) {
        let set = with_values(V::SET_COLUMNS.iter().copied(), value.update_values());

        self.update
            .set
            .extend(set.filter_map(|(c, v)| v.map(|v| (c, ExprNode::Value(v.into_value())))));
    }
}

impl<E: Relation, S> UpdateBuilder<E, S> {
    fn new() -> Self {
        Self {
            update: Update {
                table: E::TABLE,
                set: Vec::new(),
                filter: None,
            },
            refused: None,
            _p: PhantomData,
        }
    }

    fn started(self) -> UpdateBuilder<E> {
        UpdateBuilder {
            update: self.update,
            refused: self.refused,
            _p: PhantomData,
        }
    }

    /// Adds `value`'s assignments without restricting rows; combine with
    /// `filter`. A value with no assignments leaves the update empty, which
    /// rendering refuses.
    ///
    /// # Panics
    ///
    /// If `value` does not give one value per column, as its [`Updatable`]
    /// impl must.
    pub fn apply<V: Updatable<E>>(self, value: &V) -> UpdateBuilder<E> {
        let mut started = self.started();

        started.push_values(value);
        started
    }

    /// Sets a column of `E` to a field value, encoded as the entity stores it
    /// (scalar or JSON). A byte column takes any form of its bytes and a text
    /// column plain text ([`SetValue`]), so `set(User::NAME, "x")` works; a
    /// `VarChar<N>` column takes only its own type. Requires the table's
    /// `update_columns` capability ([`CanUpdateColumns`]).
    pub fn set<T, K>(
        self,
        column: Column<E, T, K>,
        value: &(impl SetValue<T, K> + ?Sized),
    ) -> UpdateBuilder<E>
    where
        E: CanUpdateColumns,
    {
        let mut started = self.started();

        started
            .update
            .set
            .push((column.name(), ExprNode::Value(value.encode_for(&column))));
        started
    }

    /// Sets a column of `E` to an expression over the columns of `E`, e.g.
    /// another column. A JSON column takes documents of its field's type
    /// ([`SetExpr`]). Requires the table's `update_columns` capability
    /// ([`CanUpdateColumns`]).
    pub fn set_expr<T, K>(
        self,
        column: Column<E, T, K>,
        expr: impl SetExpr<T, K, Scope: Within<E>>,
    ) -> UpdateBuilder<E>
    where
        E: CanUpdateColumns,
    {
        let mut started = self.started();

        started
            .update
            .set
            .push((column.name(), expr.node_for(&column)));
        started
    }

    /// Adds a condition over the columns of `E`; repeated calls are ANDed.
    /// Without one, every row is updated. A condition over another table's
    /// columns fails to compile.
    pub fn filter(self, cond: impl IntoExpr<bool, Scope: Within<E>>) -> UpdateBuilder<E> {
        let mut started = self.started();

        and_filter(&mut started.update.filter, cond.into_node());
        started
    }

    /// Finishes as an affected-row result (`u64` or `bool`).
    ///
    /// Name `R` here (`.build::<u64>()`) or in the query's own type:
    /// `query.execute` can't infer it from how its result is used.
    pub fn build<R: AffectedResult>(self) -> Query<R> {
        Query::new(Statement::Update(self.update), Expect::Affected).refusing(self.refused)
    }

    /// Finishes, returning the number of matched rows.
    pub fn affected(self) -> Query<u64> {
        self.build()
    }
}
