//! How a declared query reads its rows, chosen by the row type: `#[query]`
//! names no builder, so the type it returns picks, through these traits,
//! the calls that sort and finish the select of its rows (an entity's or a
//! model's) or a join's. Not public API.

use crate::builder::SelectBuilder;
use crate::cursor::CursorPage;
use crate::entity::{Entity, FromRow, Relation};
use crate::join::{JoinBuilder, Sources};
use crate::order::Order;
use crate::page::Paged;
use crate::query::{Query, RowsResult};
use crate::scope::{Free, InJoin, InJoinWith, Unscoped};

/// `Self`, a query's row type, checked against `B`, the builder of the
/// select `entity =` or the return type names: rows of an entity are its
/// [`SelectBuilder`]'s, rows of a model its
/// [`ModelSelect`](crate::model::ModelSelect)'s.
#[diagnostic::on_unimplemented(
    message = "a query cannot return `{Self}` rows",
    note = "a query returns its entity, a `#[derive(Model)]` struct, or a tuple of a join's sources"
)]
pub trait RowsOf<B> {
    /// `builder`, reading `Self` rows.
    fn rows(builder: B) -> B;
}

impl<E: Entity> RowsOf<SelectBuilder<E>> for E {
    fn rows(builder: SelectBuilder<E>) -> SelectBuilder<E> {
        builder
    }
}

/// The scopes a sort key of rows of `E` reads: `Within`'s, never an
/// aggregate.
#[diagnostic::on_unimplemented(
    message = "rows of `{E}` sort by their columns, not by an expression of scope `{Self}`",
    label = "a sort key of scope `{Self}`",
    note = "an aggregate groups the rows; to sort groups by one, return a `#[derive(Model)]` struct with aggregate fields"
)]
pub trait RowKey<E> {}

impl<E: Relation> RowKey<E> for E {}

impl<E: Relation> RowKey<E> for Free {}

impl<E: Relation> RowKey<E> for Unscoped {}

/// The scopes a sort key of joined rows reads, `E` the first source:
/// `WithinJoin`'s, never an aggregate.
#[diagnostic::on_unimplemented(
    message = "joined rows sort by their sources' columns, not by an expression of scope `{Self}`",
    label = "a sort key of scope `{Self}`",
    note = "an aggregate groups the rows; to sort groups by one, return a `#[derive(Model)]` struct with aggregate fields"
)]
pub trait JoinRowKey<E> {}

impl<E: Relation> JoinRowKey<E> for E {}

impl<E: Relation> JoinRowKey<E> for InJoin {}

impl<E: Relation> JoinRowKey<E> for InJoinWith<E> {}

impl<E: Relation> JoinRowKey<E> for Free {}

impl<E: Relation> JoinRowKey<E> for Unscoped {}

/// A sort key on the select of a query's rows: a column of an entity's
/// rows, which don't sort by an aggregate (it would group them), or a
/// model's column, aggregate or handle.
pub trait SortRows<K>: Sized {
    /// Adds the sort key.
    fn sort_rows(self, order: Order<K>) -> Self;
}

impl<E: Entity, K: RowKey<E>> SortRows<K> for SelectBuilder<E> {
    fn sort_rows(mut self, order: Order<K>) -> Self {
        self.select.order_by.push(order.into_ir());
        self
    }
}

/// A sort key over a join's sources: a column of a joined row. Joined rows
/// don't sort by an aggregate, which would group them.
pub trait SortBy<K>: Sized {
    /// The source handles the key is written over.
    type Sources;

    /// Adds the sort key `order` builds from the source handles.
    fn sort_by(self, order: impl FnOnce(Self::Sources) -> Order<K>) -> Self;
}

impl<S: Sources, R: FromRow, K: JoinRowKey<S::First>> SortBy<K> for JoinBuilder<S, R> {
    type Sources = S;

    fn sort_by(mut self, order: impl FnOnce(S) -> Order<K>) -> Self {
        self.select.order_by.push(order(S::handles()).into_ir());
        self
    }
}

/// Finishes the select of a query's rows into `V` rows.
pub trait FinishRows<V> {
    /// The query, with the result shape taken from `Res`.
    fn finish<Res: RowsResult<Item = V>>(self) -> Query<Res>;

    /// One page of `V`s and their total.
    fn finish_paged(self) -> Query<Paged<V>>;

    /// One keyset page of `V`s.
    fn finish_cursor(self) -> Query<CursorPage<V>>;
}

impl<E: Entity> FinishRows<E> for SelectBuilder<E> {
    fn finish<Res: RowsResult<Item = E>>(self) -> Query<Res> {
        self.build()
    }

    fn finish_paged(self) -> Query<Paged<E>> {
        self.paged()
    }

    fn finish_cursor(self) -> Query<CursorPage<E>> {
        self.cursor_page()
    }
}
