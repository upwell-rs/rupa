//! How a declared query reads its rows, chosen by the row type: `#[query]`
//! names no flag for grouping, so the type it returns decides through these
//! traits whether the select stays a select of rows or groups by a
//! `#[derive(Aggregate)]` struct. Not public API.

use std::marker::PhantomData;

use crate::builder::SelectBuilder;
use crate::cursor::CursorPage;
use crate::entity::{Entity, FromRow, Relation};
use crate::join::{JoinBuilder, Joined, Sources, Src};
use crate::order::Order;
use crate::page::Paged;
use crate::query::{Query, RowsResult};
use crate::scope::{Free, InJoin, Unscoped, WithinAggregate};

use super::{AggregateBuilder, Aggregated};

/// [`RowsOf`] marker: the rows are the select's entity, or a join's
/// `#[derive(Joined)]` struct; `M` is that struct's own marker.
#[derive(Debug)]
pub struct AsRows<M>(PhantomData<M>);

/// [`RowsOf`] marker: the rows are a `#[derive(Aggregate)]` struct, one
/// per group; `M` is [`Aggregated`]'s marker.
#[derive(Debug)]
pub struct AsGroups<M>(PhantomData<M>);

/// `Self`, a query's row type, turns `B`, a select or join builder, into
/// the builder that reads it: `B` itself for rows of the entity or a
/// `Joined` struct, an [`AggregateBuilder`] for an `Aggregate` struct.
/// `M` is inferred.
#[diagnostic::on_unimplemented(
    message = "a query cannot return `{Self}` rows",
    note = "a query returns its entity, a `#[derive(Joined)]` struct over a join's sources, or a `#[derive(Aggregate)]` struct over them"
)]
pub trait RowsOf<B, M> {
    /// The builder reading `Self` rows.
    type Builder;

    /// `builder`, reading `Self` rows.
    fn rows(builder: B) -> Self::Builder;
}

impl<E: Entity> RowsOf<SelectBuilder<E>, AsRows<()>> for E {
    type Builder = SelectBuilder<E>;

    fn rows(builder: SelectBuilder<E>) -> SelectBuilder<E> {
        builder
    }
}

impl<E: Entity, V: Aggregated<(E,), M>, M> RowsOf<SelectBuilder<E>, AsGroups<M>> for V {
    type Builder = AggregateBuilder<V, (E,), (Src<E, 0>,)>;

    fn rows(builder: SelectBuilder<E>) -> Self::Builder {
        builder.aggregate()
    }
}

impl<S: Sources, R: FromRow, V: Joined<R, M>, M> RowsOf<JoinBuilder<S, R>, AsRows<M>> for V {
    type Builder = JoinBuilder<S, R>;

    fn rows(builder: JoinBuilder<S, R>) -> JoinBuilder<S, R> {
        builder
    }
}

impl<S: Sources, R: FromRow, V: Aggregated<R, M>, M> RowsOf<JoinBuilder<S, R>, AsGroups<M>> for V {
    type Builder = AggregateBuilder<V, R, S>;

    fn rows(builder: JoinBuilder<S, R>) -> Self::Builder {
        builder.aggregate()
    }
}

/// The scopes a sort key of rows of `E` reads: `Within`'s, never an
/// aggregate.
#[diagnostic::on_unimplemented(
    message = "rows of `{E}` sort by their columns, not by an expression of scope `{Self}`",
    label = "a sort key of scope `{Self}`",
    note = "an aggregate groups the rows; to sort groups by one, return a `#[derive(Aggregate)]` struct"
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
    note = "an aggregate groups the rows; to sort groups by one, return a `#[derive(Aggregate)]` struct"
)]
pub trait JoinRowKey<E> {}

impl<E: Relation> JoinRowKey<E> for E {}

impl<E: Relation> JoinRowKey<E> for InJoin {}

impl<E: Relation> JoinRowKey<E> for Free {}

impl<E: Relation> JoinRowKey<E> for Unscoped {}

/// A sort key on either builder [`RowsOf`] gives a select: of a row of the
/// entity, or, grouped, of the fields of `V`, aggregates and keys. Rows of
/// the entity don't sort by an aggregate, which would group them.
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

impl<V, R, S: Sources, K: WithinAggregate<V, S::First>> SortRows<K> for AggregateBuilder<V, R, S> {
    fn sort_rows(self, order: Order<K>) -> Self {
        self.order_by(order)
    }
}

/// A sort key over a join's sources, on either builder [`RowsOf`] gives a
/// join: of a joined row, or, grouped, of the fields of `V`, aggregates and
/// keys. Joined rows don't sort by an aggregate, which would group them.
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

impl<V, R, S: Sources, K: WithinAggregate<V, S::First>> SortBy<K> for AggregateBuilder<V, R, S> {
    type Sources = S;

    fn sort_by(self, order: impl FnOnce(S) -> Order<K>) -> Self {
        self.order_by_with(order)
    }
}

/// Finishes any builder [`RowsOf`] gives into `V` rows.
pub trait FinishRows<V, M> {
    /// The query, with the result shape taken from `Res`.
    fn finish<Res: RowsResult<Item = V>>(self) -> Query<Res>;

    /// One page of `V`s and their total.
    fn finish_paged(self) -> Query<Paged<V>>;

    /// One keyset page of `V`s.
    fn finish_cursor(self) -> Query<CursorPage<V>>;
}

impl<E: Entity> FinishRows<E, AsRows<()>> for SelectBuilder<E> {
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

impl<S: Sources, R: FromRow, V: Joined<R, M>, M> FinishRows<V, AsRows<M>> for JoinBuilder<S, R> {
    fn finish<Res: RowsResult<Item = V>>(self) -> Query<Res> {
        self.into::<V>().build::<Res, M>()
    }

    fn finish_paged(self) -> Query<Paged<V>> {
        self.into::<V>().paged::<M>()
    }

    fn finish_cursor(self) -> Query<CursorPage<V>> {
        self.into::<V>().cursor_page::<M>()
    }
}

impl<V: Aggregated<R, M>, R, S: Sources, M> FinishRows<V, AsGroups<M>>
    for AggregateBuilder<V, R, S>
{
    fn finish<Res: RowsResult<Item = V>>(self) -> Query<Res> {
        self.build::<Res, M>()
    }

    fn finish_paged(self) -> Query<Paged<V>> {
        self.paged::<M>()
    }

    fn finish_cursor(self) -> Query<CursorPage<V>> {
        self.cursor_page::<M>()
    }
}
