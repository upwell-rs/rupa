//! Queries used as expressions: `EXISTS`, `IN` and scalar subqueries.
//!
//! A query is a plain value, so it goes where an expression does:
//!
//! ```ignore
//! let active = select::<Author>().filter(Author::ACTIVE.eq(true)).column(Author::ID);
//! select::<Book>().filter(Book::AUTHOR_ID.in_(active)).all();
//!
//! select::<Author>().filter(exists(select::<Book>().filter(Book::PRICE.gt(100)))).all();
//!
//! let top = scalar(select::<Book>().column(max(Book::PRICE)));
//! select::<Book>().filter(Book::PRICE.eq(top)).all();
//! ```
//!
//! - [`exists`] and [`not_exists`] take a select ([`ExistsQuery`]); what it
//!   projects doesn't matter.
//! - [`ExprOps::in_`](crate::ExprOps::in_) and
//!   [`not_in`](crate::ExprOps::not_in) take a single-column query
//!   ([`ColumnQuery`]: [`SelectBuilder::column`](crate::builder::SelectBuilder::column))
//!   next to lists. The query's value type must match the tested
//!   expression's, as a list's items must.
//! - [`scalar`] takes a single-column query and is its one value: an
//!   `Expr<Option<T>>`, `NULL` when the query yields no row. It expects at
//!   most one row; what more do is up to the driver (see [`scalar`]).
//!
//! A subquery has sources of its own: its columns were checked against its
//! own entity by its builder. One that reads nothing of the statement it is
//! used in has scope [`Free`]. A correlated one reads that statement's
//! columns through [`Column::outer`](crate::Column::outer), taken by
//! [`SelectBuilder::correlate`]: it has the scope of the statement it reads
//! ([`CorrelatedSelect`]), so it compiles only nested in one of that scope.
//!
//! ```ignore
//! let books = select::<Book>().correlate(Book::AUTHOR_ID.eq(Author::ID.outer()));
//! delete::<Author>().filter(not_exists(books));
//! ```
//!
//! Parameters are numbered in writing order, nested statements included, on
//! every dialect.

mod correlated;

pub use correlated::{CorrelatedColumn, CorrelatedSelect};

use crate::builder::SelectBuilder;
use crate::entity::Entity;
use crate::expr::Expr;
use crate::ir::{ExprNode, Select, Statement, Subquery, SubqueryKind};
use crate::join::JoinBuilder;
use crate::query::Query;
use crate::scope::Free;
use crate::value::ScalarColumn;

/// A query usable in `EXISTS (..)`: a select, of one table or a join, or a
/// finished query of rows.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be used in `EXISTS`",
    label = "expected a select",
    note = "`exists` takes a select builder (`select::<E>().filter(..)`) or a query of rows"
)]
pub trait ExistsQuery {
    /// What the query reads of the statement it is used in: [`Free`] for a
    /// self-contained query.
    type Scope;

    /// The nested statement.
    fn into_query(self) -> Statement;
}

impl<E: Entity> ExistsQuery for SelectBuilder<E> {
    type Scope = Free;

    fn into_query(self) -> Statement {
        rows_only(self.select)
    }
}

impl<S, R> ExistsQuery for JoinBuilder<S, R> {
    type Scope = Free;

    fn into_query(self) -> Statement {
        rows_only(self.select)
    }
}

/// `select` without what `EXISTS` ignores: its projection, which a grouped
/// select could not hold, and its ordering. Paging stays, as it changes
/// whether a row is left.
pub(crate) fn rows_only(mut select: Select) -> Statement {
    select.projection.clear();
    select.order_by.clear();

    Statement::Select(select)
}

impl<T> ExistsQuery for Query<Vec<T>> {
    type Scope = Free;

    fn into_query(self) -> Statement {
        self.into_statement()
    }
}

/// A query of one column of `Value`s, usable as an `IN` list and as a
/// [`scalar`] value: [`SelectBuilder::column`](crate::builder::SelectBuilder::column)
/// and its join and grouped forms.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a query of one column",
    label = "expected a single-column query",
    note = "select one column with `.column(..)`: `select::<E>().column(E::FIELD)`"
)]
pub trait ColumnQuery {
    /// The column's value type.
    type Value: ScalarColumn;

    /// What the query reads of the statement it is used in: [`Free`] for a
    /// self-contained query.
    type Scope;

    /// The nested statement.
    fn into_query(self) -> Statement;
}

impl<T: ScalarColumn> ColumnQuery for Query<Vec<T>> {
    type Value = T;
    type Scope = Free;

    fn into_query(self) -> Statement {
        self.into_statement()
    }
}

/// `EXISTS (query)`: whether `query` yields a row.
pub fn exists<Q: ExistsQuery>(query: Q) -> Expr<bool, Q::Scope> {
    subquery(SubqueryKind::Exists, query.into_query())
}

/// `NOT EXISTS (query)`: whether `query` yields no row.
pub fn not_exists<Q: ExistsQuery>(query: Q) -> Expr<bool, Q::Scope> {
    subquery(SubqueryKind::NotExists, query.into_query())
}

/// `(query)`: the one value `query` yields, `NULL` when it yields no row.
///
/// A scalar subquery expects at most one row. What more rows do is up to
/// each driver: it either fails the statement as usual, with
/// [`ErrorKind::TooManyRows`](crate::ErrorKind::TooManyRows) like a
/// `.one()` that matched several rows, or takes the first row. rupa's
/// drivers:
///
/// - PostgreSQL, MySQL and the memory backend fail the statement.
/// - SQLite would take the first row, so rupa refuses to render on SQLite
///   a scalar subquery it cannot prove yields at most one row: one other
///   than an aggregate without grouping, a filter on its table's whole
///   primary key (against values or columns of an enclosing statement), or
///   a limit of one. The refusal is
///   `SubqueryRefusal::ScalarRows` of `rupa-sql`.
///
/// Add `.limit(1)` to the subquery to accept its first row explicitly, the
/// same on every driver; with an `order_by`, that row is defined.
pub fn scalar<Q: ColumnQuery>(
    query: Q,
) -> Expr<Option<<Q::Value as ScalarColumn>::Base>, Q::Scope> {
    subquery(SubqueryKind::Scalar(Q::Value::SQL_TYPE), query.into_query())
}

fn subquery<T, S>(kind: SubqueryKind, query: Statement) -> Expr<T, S> {
    Expr::from_node(ExprNode::Subquery(Box::new(Subquery::new(kind, query))))
}

/// `expr IN (query)`, or `NOT IN` when `negated`.
pub(crate) fn in_query(expr: ExprNode, query: Statement, negated: bool) -> ExprNode {
    let kind = match negated {
        true => SubqueryKind::NotIn(expr),
        false => SubqueryKind::In(expr),
    };

    ExprNode::Subquery(Box::new(Subquery::new(kind, query)))
}
