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
//!   ([`Src::col`](crate::Src::col)) has scope [`InJoin`];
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
//! Scopes only type the builder. The IR, the rendered SQL and the
//! statement-cache keys don't depend on them, and every column still
//! records its table, so a statement given a column of a table it doesn't
//! read is refused before it runs
//! ([`Statement::check_sources`](crate::ir::Statement::check_sources)),
//! whatever the scope said.

use crate::column::Dynamic;
use crate::entity::Relation;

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
    note = "take the columns of a join through its source handles (`|(a, b)| b.col(..)`); a plain column names the first source, `{E}`"
)]
pub trait WithinJoin<E> {}

impl<E: Relation> WithinJoin<E> for E {}

impl<E: Relation> WithinJoin<E> for InJoin {}

impl<E: Relation> WithinJoin<E> for Free {}

impl<E: Relation> WithinJoin<E> for Unscoped {}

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

impl Merge<Dynamic> for Dynamic {
    type Out = Dynamic;
}

impl Merge<Free> for Dynamic {
    type Out = Dynamic;
}

impl Merge<Unscoped> for Dynamic {
    type Out = Unscoped;
}

#[cfg(test)]
mod tests;
