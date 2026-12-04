//! The table an expression reads, as a type: an expression's *scope*.
//!
//! Every [`Expr<T, S>`](crate::Expr) carries its scope `S` next to its value
//! type `T`, so a statement can refuse, at compile time, an expression over
//! columns of another table:
//!
//! - a column handle of relation `E` (`User::EMAIL`) has scope `E`;
//! - bound values and literals (`bind(5)`, `"x"`) have scope [`Free`]: they
//!   read no table;
//! - a column taken through a join's source handle
//!   ([`Src::col`](crate::Src::col)) has scope [`InJoin`], and one mixed
//!   with plain columns of `E`, which name the first source, has scope
//!   [`InJoinWith<E>`](InJoinWith);
//! - a column of a table known only by name
//!   ([`Column::dynamic`](crate::Column::dynamic)) has scope
//!   [`Dynamic`]: its table is checked at run time only;
//! - [`Unscoped`] is not tracked at all: the default of `Expr<T>`, what
//!   [`Expr::unscoped`](crate::Expr::unscoped) turns any expression into,
//!   and what a DSL function's lowering works with.
//!
//! Operators combine the scopes of their operands through [`Merge`]: a
//! free operand takes the other's scope, two operands of one table keep it,
//! an unscoped operand makes the whole expression unscoped, and two tables
//! fail to compile. A statement on relation `E` takes
//! conditions whose scope is [`Within<E>`]; a join takes those whose scope
//! is [`WithinJoin`] of its first source.
//!
//! Aggregates have scopes of their own: `count(Book::ID)` has scope
//! [`Agg<Book>`](Agg), which no condition on rows accepts ([`Within`]) and
//! a `HAVING` condition does ([`WithinGroup`]); a window aggregate
//! (`count_all().over()`) has scope [`Over`], which only a projection
//! takes ([`Projected`]).
//!
//! A subquery reads columns of the statement it is nested in through
//! [`Column::outer`](crate::Column::outer), of scope [`Outer<S>`](Outer);
//! mixed with the subquery's own columns of `E`, they make
//! [`Correlated<E, S>`](Correlated). A correlated subquery takes them in
//! its own clauses ([`WithinCorrelated`] and its siblings) and has scope
//! `S` itself, which the enclosing statement checks as usual.
//!
//! Scopes only type the builder. The IR, the rendered SQL and the
//! statement-cache keys don't depend on them, and every column still
//! records its table, so a statement given a column of a table it doesn't
//! read is refused before it runs
//! ([`Statement::check_sources`](crate::ir::Statement::check_sources)),
//! whatever the scope said.

use std::marker::PhantomData;

use crate::column::Dynamic;
use crate::entity::Relation;

mod correlated;

pub use correlated::{
    Correlated, CorrelatesWith, Outer, ProjectedCorrelated, WithinCorrelated, WithinCorrelatedGroup,
};

/// The scope of an expression that reads no table: bound values and
/// literals. It merges into any other scope, and any statement accepts it.
#[derive(Debug, Clone, Copy)]
pub struct Free;

/// The scope of an expression whose table is not tracked at compile time:
/// the default of `Expr<T>`, and what [`Expr::unscoped`](crate::Expr::unscoped)
/// produces. Every statement accepts it; the columns it names are checked
/// against the statement's tables before it runs.
#[derive(Debug, Clone, Copy)]
pub struct Unscoped;

/// The scope of a column taken through a join's source handle
/// ([`Src::col`](crate::Src::col), `on!`): it names its own row source, so
/// a join accepts it, and a single-table statement does not.
#[derive(Debug, Clone, Copy)]
pub struct InJoin;

/// The scope of an expression over a join's source handles ([`InJoin`])
/// and plain columns of `E`, which name the join's first source
/// (`r.rows.gt(2).and(Order::STATUS.eq(..))` in a model's closure). A join
/// whose first source is `E` accepts it ([`WithinJoin<E>`](WithinJoin)); a
/// join from another table refuses it, as it refuses the plain column.
#[derive(Debug, Clone, Copy)]
pub struct InJoinWith<E>(PhantomData<fn() -> E>);

/// Combines two scopes: the scope of an expression with operands of scopes
/// `Self` and `Rhs`. [`Free`] takes the other's scope; [`Unscoped`] makes
/// the result unscoped; equal scopes stay; two different tables do not
/// combine, so the expression fails to compile.
#[diagnostic::on_unimplemented(
    message = "an expression cannot combine columns of `{Self}` with columns of `{Rhs}`",
    label = "columns of `{Self}` and `{Rhs}` in one expression",
    note = "an expression over one table reads that table's columns only; in a join, take every column through its source handle (`src.col(..)`), and a dynamic column (`Column::dynamic`) needs `.unscoped()` to mix with typed ones"
)]
pub trait Merge<Rhs> {
    /// The combined scope.
    type Out;
}

/// The scope of an expression with operands of scopes `A` and `B`.
pub type Merged<A, B> = <A as Merge<B>>::Out;

/// The scopes a statement on relation `E` accepts: `E` itself, [`Free`] and
/// [`Unscoped`]. Not a join's [`InJoin`], nor [`Dynamic`]: a dynamic column
/// is accepted only after [`Expr::unscoped`](crate::Expr::unscoped), which
/// leaves its table to the run-time check.
#[diagnostic::on_unimplemented(
    message = "this expression reads columns of `{Self}`, but the statement works on `{E}`",
    label = "an expression over `{Self}`, where one over `{E}` is expected",
    note = "use columns of `{E}` only; a column of a table known only by name (`Column::dynamic`) is accepted after `.unscoped()`, which leaves its table to the run-time check"
)]
pub trait Within<E> {}

impl<E: Relation> Within<E> for E {}

impl<E: Relation> Within<E> for Free {}

impl<E: Relation> Within<E> for Unscoped {}

/// The scopes a join whose first source is `E` accepts: columns taken
/// through source handles ([`InJoin`]), plain columns of `E` (a plain
/// column names the first source), [`Free`] and [`Unscoped`].
#[diagnostic::on_unimplemented(
    message = "this join condition reads columns of `{Self}` without a source handle",
    label = "an expression over `{Self}`",
    note = "take the columns of a join through its source handles (`|(a, b)| b.col(..)`); a plain column names the first source, `{E}`; an aggregate (`Agg<..>`) is a condition on groups, which `having` takes"
)]
pub trait WithinJoin<E> {}

impl<E: Relation> WithinJoin<E> for E {}

impl<E: Relation> WithinJoin<E> for InJoin {}

impl<E: Relation> WithinJoin<E> for InJoinWith<E> {}

impl<E: Relation> WithinJoin<E> for Free {}

impl<E: Relation> WithinJoin<E> for Unscoped {}

/// The scope of an aggregate over expressions of scope `S`
/// ([`count`](crate::aggregate::count) and its siblings): one value per
/// group. A `HAVING` condition accepts it ([`WithinGroup`]); a condition on
/// rows does not, and neither does another aggregate's argument.
#[derive(Debug, Clone, Copy)]
pub struct Agg<S>(PhantomData<fn() -> S>);

/// The scope of a window aggregate (`count_all().over()`): one value per
/// row of the result. A projection takes it ([`Projected`]); a condition,
/// `HAVING` included, does not.
#[derive(Debug, Clone, Copy)]
pub struct Over;

/// The scopes a `HAVING` condition on relation `E` accepts: aggregates
/// over `E` ([`Agg`]), plain columns of `E` (grouping keys only, checked
/// when the statement runs), [`Free`] and [`Unscoped`].
#[diagnostic::on_unimplemented(
    message = "this expression cannot stand in a grouped select on `{E}`",
    label = "an expression of scope `{Self}`",
    note = "a HAVING condition reads aggregates over `{E}` (`count(..)`, `sum(..)`, ..) and grouped columns of `{E}`; a window aggregate (`.over()`) is not allowed there"
)]
pub trait WithinGroup<E> {}

impl<E: Relation> WithinGroup<E> for E {}

impl<E: Relation> WithinGroup<E> for Free {}

impl<E: Relation> WithinGroup<E> for Unscoped {}

impl<E: Relation, S: Within<E>> WithinGroup<E> for Agg<S> {}

/// [`WithinGroup`] for a join whose first source is `E`: aggregates over
/// the join's sources, grouped columns taken through source handles or of
/// `E`, [`Free`] and [`Unscoped`].
#[diagnostic::on_unimplemented(
    message = "this expression cannot stand in a grouped join",
    label = "an expression of scope `{Self}`",
    note = "take the columns of a join through its source handles (`|(a, b)| count(b.col(..))`); a window aggregate (`.over()`) is not allowed in HAVING"
)]
pub trait WithinJoinGroup<E> {}

impl<E: Relation> WithinJoinGroup<E> for E {}

impl<E: Relation> WithinJoinGroup<E> for InJoin {}

impl<E: Relation> WithinJoinGroup<E> for InJoinWith<E> {}

impl<E: Relation> WithinJoinGroup<E> for Free {}

impl<E: Relation> WithinJoinGroup<E> for Unscoped {}

impl<E: Relation, S: WithinJoin<E>> WithinJoinGroup<E> for Agg<S> {}

/// The scopes a single projected expression or a sort key of a select on
/// relation `E` accepts: those of [`WithinGroup`] and window aggregates
/// ([`Over`]).
#[diagnostic::on_unimplemented(
    message = "this expression cannot be selected from or sort a select on `{E}`",
    label = "an expression of scope `{Self}`",
    note = "a select on `{E}` projects and sorts by its columns, aggregates over them and window aggregates; use columns of `{E}` only"
)]
pub trait Projected<E> {}

impl<E: Relation> Projected<E> for E {}

impl<E: Relation> Projected<E> for Over {}

impl<E: Relation> Projected<E> for Free {}

impl<E: Relation> Projected<E> for Unscoped {}

impl<E: Relation, S: Within<E>> Projected<E> for Agg<S> {}

/// [`Projected`] for a join whose first source is `E`: the scopes of
/// [`WithinJoinGroup`] and window aggregates ([`Over`]).
#[diagnostic::on_unimplemented(
    message = "this expression cannot be selected from or sort the join",
    label = "an expression of scope `{Self}`",
    note = "take the columns of a join through its source handles (`|(a, b)| b.col(..)`); a plain column names the first source, `{E}`"
)]
pub trait ProjectedInJoin<E> {}

impl<E: Relation> ProjectedInJoin<E> for E {}

impl<E: Relation> ProjectedInJoin<E> for InJoin {}

impl<E: Relation> ProjectedInJoin<E> for InJoinWith<E> {}

impl<E: Relation> ProjectedInJoin<E> for Over {}

impl<E: Relation> ProjectedInJoin<E> for Free {}

impl<E: Relation> ProjectedInJoin<E> for Unscoped {}

impl<E: Relation, S: WithinJoin<E>> ProjectedInJoin<E> for Agg<S> {}

/// The scopes an aggregate's argument may have: anything but another
/// aggregate, so aggregates don't nest.
#[diagnostic::on_unimplemented(
    message = "an aggregate cannot read an expression of scope `{Self}`",
    label = "an aggregate (or a window aggregate) inside an aggregate",
    note = "aggregates do not nest: `count(sum(..))` has no meaning in one SELECT"
)]
pub trait RowScope {}

impl<E: Relation> RowScope for E {}

impl RowScope for Free {}

impl RowScope for Unscoped {}

impl RowScope for InJoin {}

impl<E> RowScope for InJoinWith<E> {}

impl RowScope for Dynamic {}

impl<S> Merge<S> for Free {
    type Out = S;
}

impl<S> Merge<S> for Unscoped {
    type Out = Unscoped;
}

impl<E: Relation> Merge<E> for E {
    type Out = E;
}

impl<E: Relation> Merge<Free> for E {
    type Out = E;
}

impl<E: Relation> Merge<Unscoped> for E {
    type Out = Unscoped;
}

impl Merge<InJoin> for InJoin {
    type Out = InJoin;
}

impl Merge<Free> for InJoin {
    type Out = InJoin;
}

impl Merge<Unscoped> for InJoin {
    type Out = Unscoped;
}

impl<E: Relation> Merge<InJoin> for E {
    type Out = InJoinWith<E>;
}

impl<E: Relation> Merge<E> for InJoin {
    type Out = InJoinWith<E>;
}

impl<E: Relation> Merge<InJoinWith<E>> for E {
    type Out = InJoinWith<E>;
}

impl<E: Relation> Merge<E> for InJoinWith<E> {
    type Out = InJoinWith<E>;
}

impl<E> Merge<InJoinWith<E>> for InJoin {
    type Out = InJoinWith<E>;
}

impl<E> Merge<InJoin> for InJoinWith<E> {
    type Out = InJoinWith<E>;
}

impl<E> Merge<InJoinWith<E>> for InJoinWith<E> {
    type Out = InJoinWith<E>;
}

impl<E> Merge<Free> for InJoinWith<E> {
    type Out = InJoinWith<E>;
}

impl<E> Merge<Unscoped> for InJoinWith<E> {
    type Out = Unscoped;
}

impl<S: Merge<InJoinWith<E>>, E> Merge<InJoinWith<E>> for Agg<S> {
    type Out = Agg<Merged<S, InJoinWith<E>>>;
}

impl<E, S> Merge<Agg<S>> for InJoinWith<E>
where
    InJoinWith<E>: Merge<S>,
{
    type Out = Agg<Merged<InJoinWith<E>, S>>;
}

impl Merge<Dynamic> for Dynamic {
    type Out = Dynamic;
}

impl Merge<Free> for Dynamic {
    type Out = Dynamic;
}

impl Merge<Unscoped> for Dynamic {
    type Out = Unscoped;
}

impl<S: Merge<T>, T> Merge<Agg<T>> for Agg<S> {
    type Out = Agg<Merged<S, T>>;
}

impl<S> Merge<Free> for Agg<S> {
    type Out = Agg<S>;
}

impl<S> Merge<Unscoped> for Agg<S> {
    type Out = Unscoped;
}

impl<S: Merge<E>, E: Relation> Merge<E> for Agg<S> {
    type Out = Agg<Merged<S, E>>;
}

impl<S: Merge<InJoin>> Merge<InJoin> for Agg<S> {
    type Out = Agg<Merged<S, InJoin>>;
}

impl<E: Relation + Merge<S>, S> Merge<Agg<S>> for E {
    type Out = Agg<Merged<E, S>>;
}

impl<S> Merge<Agg<S>> for InJoin
where
    InJoin: Merge<S>,
{
    type Out = Agg<Merged<InJoin, S>>;
}

impl Merge<Over> for Over {
    type Out = Over;
}

impl Merge<Free> for Over {
    type Out = Over;
}

impl Merge<Unscoped> for Over {
    type Out = Unscoped;
}

#[cfg(test)]
mod tests;
