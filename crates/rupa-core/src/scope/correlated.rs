//! Scopes of correlated subqueries: [`Outer`] columns and the
//! [`Correlated`] expressions that mix them with a subquery's own.

use std::marker::PhantomData;

use super::{Agg, Free, Merge, Merged, Over, RowScope, Unscoped};
use crate::entity::Relation;

/// The scope of a column of the statement a subquery is nested in, whose
/// own scope is `S`: [`Column::outer`](crate::Column::outer). Only a
/// correlated subquery's clauses accept it
/// ([`SelectBuilder::correlate`](crate::builder::SelectBuilder::correlate)).
#[derive(Debug, Clone, Copy)]
pub struct Outer<S>(PhantomData<fn() -> S>);

/// The scope of an expression over columns of a subquery's relation `E`
/// and of the statement it is nested in, of scope `S`:
/// `Book::AUTHOR_ID.eq(Author::ID.outer())` has scope
/// `Correlated<Book, Author>`.
#[derive(Debug, Clone, Copy)]
pub struct Correlated<E, S>(PhantomData<fn() -> (E, S)>);

/// The conditions that make a select of `E` a correlated subquery of a
/// statement of scope `S`: those reading a column of that statement
/// ([`Outer<S>`](Outer), alone or with columns of `E`).
#[diagnostic::on_unimplemented(
    message = "`correlate` takes a condition that reads the enclosing statement, not one of scope `{Self}`",
    label = "a condition that reads no column of the enclosing statement",
    note = "take the enclosing statement's columns with `.outer()`: `Book::AUTHOR_ID.eq(Author::ID.outer())`; a condition on `{E}` alone goes in `filter`"
)]
pub trait CorrelatesWith<E, S> {}

impl<E: Relation, S> CorrelatesWith<E, S> for Outer<S> {}

impl<E: Relation, S> CorrelatesWith<E, S> for Correlated<E, S> {}

/// The scopes the conditions of a correlated subquery on `E`, nested in a
/// statement of scope `S`, accept: those of [`Within<E>`](super::Within), columns of the
/// enclosing statement ([`Outer<S>`](Outer)) and both mixed
/// ([`Correlated<E, S>`](Correlated)).
#[diagnostic::on_unimplemented(
    message = "this expression reads columns of `{Self}`, but the subquery works on `{E}` within a statement of scope `{S}`",
    label = "an expression over `{Self}`",
    note = "a correlated subquery reads columns of `{E}`, and columns of the enclosing statement through `.outer()`"
)]
pub trait WithinCorrelated<E, S> {}

impl<E: Relation, S> WithinCorrelated<E, S> for E {}

impl<E: Relation, S> WithinCorrelated<E, S> for Free {}

impl<E: Relation, S> WithinCorrelated<E, S> for Unscoped {}

impl<E: Relation, S> WithinCorrelated<E, S> for Outer<S> {}

impl<E: Relation, S> WithinCorrelated<E, S> for Correlated<E, S> {}

/// [`WithinGroup`](super::WithinGroup) for a correlated subquery on `E` nested in a statement
/// of scope `S`: also columns of that statement, and aggregates compared
/// with them.
#[diagnostic::on_unimplemented(
    message = "this expression cannot stand in a grouped correlated subquery on `{E}`",
    label = "an expression of scope `{Self}`",
    note = "a HAVING condition reads aggregates over `{E}`, grouped columns of `{E}`, and columns of the enclosing statement through `.outer()`"
)]
pub trait WithinCorrelatedGroup<E, S> {}

impl<E: Relation, S> WithinCorrelatedGroup<E, S> for E {}

impl<E: Relation, S> WithinCorrelatedGroup<E, S> for Free {}

impl<E: Relation, S> WithinCorrelatedGroup<E, S> for Unscoped {}

impl<E: Relation, S> WithinCorrelatedGroup<E, S> for Outer<S> {}

impl<E: Relation, S> WithinCorrelatedGroup<E, S> for Correlated<E, S> {}

impl<E: Relation, S, X: WithinCorrelated<E, S>> WithinCorrelatedGroup<E, S> for Agg<X> {}

/// [`Projected`](super::Projected) for a correlated subquery on `E` nested in a statement of
/// scope `S`: also columns of that statement, and expressions mixing them
/// with columns or aggregates of `E`.
#[diagnostic::on_unimplemented(
    message = "this expression cannot be selected from or sort a correlated subquery on `{E}`",
    label = "an expression of scope `{Self}`",
    note = "a correlated subquery projects and sorts by columns of `{E}`, aggregates over them, and columns of the enclosing statement through `.outer()`"
)]
pub trait ProjectedCorrelated<E, S> {}

impl<E: Relation, S> ProjectedCorrelated<E, S> for E {}

impl<E: Relation, S> ProjectedCorrelated<E, S> for Over {}

impl<E: Relation, S> ProjectedCorrelated<E, S> for Free {}

impl<E: Relation, S> ProjectedCorrelated<E, S> for Unscoped {}

impl<E: Relation, S> ProjectedCorrelated<E, S> for Outer<S> {}

impl<E: Relation, S> ProjectedCorrelated<E, S> for Correlated<E, S> {}

impl<E: Relation, S, X: WithinCorrelated<E, S>> ProjectedCorrelated<E, S> for Agg<X> {}

/// An aggregate over columns of the subquery and of the enclosing
/// statement aggregates the subquery's rows, as in SQL. An aggregate over
/// enclosing columns alone would aggregate the enclosing statement's rows,
/// so [`Outer`] is no row scope.
impl<E, S> RowScope for Correlated<E, S> {}

impl<S: Merge<T>, T> Merge<Outer<T>> for Outer<S> {
    type Out = Outer<Merged<S, T>>;
}

impl<S> Merge<Free> for Outer<S> {
    type Out = Outer<S>;
}

impl<S> Merge<Unscoped> for Outer<S> {
    type Out = Unscoped;
}

impl<E: Relation, S> Merge<E> for Outer<S> {
    type Out = Correlated<E, S>;
}

impl<E: Relation, S> Merge<Outer<S>> for E {
    type Out = Correlated<E, S>;
}

impl<E: Relation, S> Merge<E> for Correlated<E, S> {
    type Out = Correlated<E, S>;
}

impl<E: Relation, S> Merge<Correlated<E, S>> for E {
    type Out = Correlated<E, S>;
}

impl<E, S: Merge<T>, T> Merge<Outer<T>> for Correlated<E, S> {
    type Out = Correlated<E, Merged<S, T>>;
}

impl<E, S, T: Merge<S>> Merge<Correlated<E, S>> for Outer<T> {
    type Out = Correlated<E, Merged<T, S>>;
}

impl<E, S: Merge<T>, T> Merge<Correlated<E, T>> for Correlated<E, S> {
    type Out = Correlated<E, Merged<S, T>>;
}

impl<E, S> Merge<Free> for Correlated<E, S> {
    type Out = Correlated<E, S>;
}

impl<E, S> Merge<Unscoped> for Correlated<E, S> {
    type Out = Unscoped;
}

impl<S: Merge<Outer<T>>, T> Merge<Outer<T>> for Agg<S> {
    type Out = Agg<Merged<S, Outer<T>>>;
}

impl<S, T> Merge<Agg<S>> for Outer<T>
where
    Outer<T>: Merge<S>,
{
    type Out = Agg<Merged<Outer<T>, S>>;
}

impl<S: Merge<Correlated<E, T>>, E, T> Merge<Correlated<E, T>> for Agg<S> {
    type Out = Agg<Merged<S, Correlated<E, T>>>;
}

impl<S, E, T> Merge<Agg<S>> for Correlated<E, T>
where
    Correlated<E, T>: Merge<S>,
{
    type Out = Agg<Merged<Correlated<E, T>, S>>;
}
