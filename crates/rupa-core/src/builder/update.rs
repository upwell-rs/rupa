//! `UPDATE`.

use std::marker::PhantomData;

use crate::capability::{CanUpdateColumns, RowKey, Updatable, shape_key};
use crate::column::__private::with_values;
use crate::column::{Column, SetExpr, SetValue};
use crate::entity::Relation;
use crate::error::WriteError;
use crate::exec::graph::Graph;
use crate::exec::{UpdateOf, Write};
use crate::expr::IntoExpr;
use crate::ir::{ExprNode, Statement, Update};
use crate::key::{KeyError, KeyRefs};
use crate::model::NestedUpdate;
use crate::query::{AffectedResult, Expect, Query};
use crate::scope::Within;

use super::value::UpdateValue;
use super::{and_filter, keyed_filter, slot_filter, slots};

/// Starts an update of `E` rows, an entity or a `rupa::table!` relation;
/// set columns with `one` or `apply` (an [`Updatable<E>`] shape), or with
/// `set` or `set_expr` (the table's `update_columns` capability), and
/// restrict it with `filter`. `one` also takes a model with nested rows,
/// alone, and writes them all ([`UpdateValue<E>`]).
pub fn update<E: Relation>() -> UpdateBuilder<E> {
    UpdateBuilder {
        update: Update {
            table: E::TABLE,
            set: Vec::new(),
            filter: None,
        },
        refused: None,
        _e: PhantomData,
    }
}

/// An update being built, of assignments and a filter.
#[derive(Debug, Clone)]
#[must_use = "an update does nothing until it is built into a query and executed"]
pub struct UpdateBuilder<E> {
    update: Update,
    refused: Option<KeyError>,
    _e: PhantomData<fn() -> E>,
}

impl<E: Relation> UpdateBuilder<E> {
    /// Updates the row `value` identifies, with the rows nested in it if it
    /// is a model that writes some.
    ///
    /// An [`Updatable<E>`] shape with a key (a full entity, or a patch with an
    /// id) gives this builder back, to take further assignments and filters
    /// and to count the rows it matched. A key that cannot identify a row (a
    /// hand-written [`Updatable::write_key`] refusing it) makes the query fail
    /// with [`ResultError::Key`](crate::ResultError::Key) before it runs, so
    /// nothing is updated.
    ///
    /// A model with nested rows gives a [`Write`] of all its rows or none. It
    /// alone says what is written: after `set`, `set_expr`, `apply`, `filter`
    /// or another `one`, the write fails with [`WriteError::Combined`] before
    /// anything is sent, or with the error of a key refused before. A row
    /// that does not exist is [`WriteError::NotFound`], and a model whose key
    /// is `None` is [`WriteError::NoKey`]. `returning_model` asks it for the
    /// model as it is stored then; an update of a shape can't give that back.
    ///
    /// # Panics
    ///
    /// If a shape does not give one value per column, as its [`Updatable`]
    /// impl must.
    pub fn one<V: UpdateValue<E>>(self, value: &V) -> V::Update {
        V::update(self, value)
    }

    /// [`one`](Self::one) of a shape.
    pub(super) fn one_shape<V: Updatable<E>>(mut self, value: &V) -> Self
    where
        V::Key: RowKey,
    {
        let (filter, refused) = keyed_filter(
            E::ID_COLUMNS,
            shape_key::<E, V>(value).map(KeyRefs::into_owned),
        );

        self.push_values(value);
        and_filter(&mut self.update.filter, filter);
        self.refused = self.refused.or(refused);
        self
    }

    /// [`one`](Self::one) of a model with nested rows, which this builder
    /// must hold nothing besides.
    pub(super) fn one_nested<M: NestedUpdate<E>>(self, model: &M) -> Write<(), UpdateOf<E, M>> {
        let bare = self.update.set.is_empty() && self.update.filter.is_none();
        let graph = match self.refused {
            Some(refused) => Graph::failing(refused.into()),
            None if !bare => Graph::failing(WriteError::Combined { table: E::TABLE }.into()),
            None => Graph::updating::<E, _>(model),
        };

        Write::new(graph, |_| Ok(()))
    }

    /// [`one`](Self::one) of a shape built once: each column of `V` set to slot `n`, in
    /// order, then the id columns equal to the slots after, which a call
    /// binds to the value's assignments and key
    /// ([`update_row`](crate::capability::update_row)). Not public API.
    #[doc(hidden)]
    pub fn one_slots<V: Updatable<E>>(mut self) -> Self
    where
        V::Key: RowKey,
    {
        let set = V::SET_COLUMNS.len();

        self.update
            .set
            .extend(V::SET_COLUMNS.iter().copied().zip(slots(0, set)));
        and_filter(&mut self.update.filter, slot_filter::<E>(set));
        self
    }

    /// Adds `value`'s assignments without restricting rows; combine with
    /// `filter`. A value with no assignments leaves the update empty, which
    /// rendering refuses.
    ///
    /// # Panics
    ///
    /// If `value` does not give one value per column, as its [`Updatable`]
    /// impl must.
    pub fn apply<V: Updatable<E>>(mut self, value: &V) -> Self {
        self.push_values(value);
        self
    }

    fn push_values<V: Updatable<E>>(&mut self, value: &V) {
        let set = with_values(V::SET_COLUMNS.iter().copied(), value.update_values());

        self.update
            .set
            .extend(set.filter_map(|(c, v)| v.map(|v| (c, ExprNode::Value(v.into_value())))));
    }

    /// Sets a column of `E` to a field value, encoded as the entity stores it
    /// (scalar or JSON). A byte column takes any form of its bytes and a text
    /// column plain text ([`SetValue`]), so `set(User::NAME, "x")` works; a
    /// `VarChar<N>` column takes only its own type. Requires the table's
    /// `update_columns` capability ([`CanUpdateColumns`]).
    pub fn set<T, K>(
        mut self,
        column: Column<E, T, K>,
        value: &(impl SetValue<T, K> + ?Sized),
    ) -> Self
    where
        E: CanUpdateColumns,
    {
        self.update
            .set
            .push((column.name(), ExprNode::Value(value.encode_for(&column))));
        self
    }

    /// Sets a column of `E` to an expression over the columns of `E`, e.g.
    /// another column. A JSON column takes documents of its field's type
    /// ([`SetExpr`]). Requires the table's `update_columns` capability
    /// ([`CanUpdateColumns`]).
    pub fn set_expr<T, K>(
        mut self,
        column: Column<E, T, K>,
        expr: impl SetExpr<T, K, Scope: Within<E>>,
    ) -> Self
    where
        E: CanUpdateColumns,
    {
        self.update
            .set
            .push((column.name(), expr.node_for(&column)));
        self
    }

    /// Adds a condition over the columns of `E`; repeated calls are ANDed.
    /// Without one, every row is updated. A condition over another table's
    /// columns fails to compile.
    pub fn filter(mut self, cond: impl IntoExpr<bool, Scope: Within<E>>) -> Self {
        and_filter(&mut self.update.filter, cond.into_node());
        self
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
