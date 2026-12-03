//! Grouping and aggregates on a select: `GROUP BY`, `HAVING`, a single
//! projected expression and `COUNT(*)`.

use crate::aggregate::count_all;
use crate::entity::Entity;
use crate::expr::{ExprOps, IntoExpr};
use crate::ir::{Select, Statement};
use crate::query::{Expect, Query, QueryResult};
use crate::scope::{Projected, Within, WithinGroup};

use super::SelectBuilder;
use super::and_filter;

impl<E: Entity> SelectBuilder<E> {
    /// Groups the rows by `key`; repeated calls add keys. The select then
    /// yields a row per group, and reads a column only through a key or an
    /// aggregate ([`column`](Self::column), and `#[derive(Aggregate)]`).
    /// A key over another table, or an aggregate, fails to compile.
    pub fn group_by(mut self, key: impl ExprOps<Scope: Within<E>>) -> Self {
        self.select.group_by.push(key.into_expr_node());
        self
    }

    /// Adds a condition over each group; repeated calls are ANDed. It reads
    /// aggregates ([`count`](crate::aggregate::count), ..) and grouping
    /// keys: `having(count(Book::ID).gt(5))`. A `HAVING` alone groups every
    /// row into one group.
    pub fn having(mut self, cond: impl IntoExpr<bool, Scope: WithinGroup<E>>) -> Self {
        and_filter(&mut self.select.having, cond.into_node());
        self
    }

    /// Selects `x` alone, one value per row (or per group when grouped):
    /// `select::<Book>().group_by(Book::AUTHOR_ID).column(Book::AUTHOR_ID)`
    /// is a `Query<Vec<i64>>`. `x` is a column of `E`, a grouping key or an
    /// aggregate.
    ///
    /// The value type is a scalar other than `bool` and bytes (see
    /// [`FromRow`](crate::FromRow)), or an `Option` of any scalar: a nullable column or an
    /// aggregate that is `NULL` over no rows (`sum`, `min`, ..) reads as
    /// `Vec<Option<T>>`.
    pub fn column<X>(self, x: X) -> Query<Vec<X::Ty>>
    where
        X: ExprOps<Scope: Projected<E>>,
        Vec<X::Ty>: QueryResult,
    {
        single(self.select, x, Expect::Many)
    }

    /// The number of rows the filter accepts, as `SELECT COUNT(*)`.
    /// Ordering, limit and offset are discarded. A grouped select counts
    /// each group's rows, which is more than the one row an `i64` decodes
    /// from: there, select `column(count_all())` instead.
    pub fn count(self) -> Query<i64> {
        counting(self.select)
    }
}

/// `SELECT COUNT(*)` of the rows `select` filters, its ordering, limit and
/// offset discarded.
pub(crate) fn counting(mut select: Select) -> Query<i64> {
    select.order_by.clear();
    select.limit = None;
    select.offset = None;
    single(select, count_all(), Expect::ExactlyOne)
}

/// `select` projecting `x` alone, decoded as `R`: every row (`Many`), or
/// with `expect`, one.
pub(crate) fn single<X: ExprOps, R: QueryResult>(
    mut select: Select,
    x: X,
    expect: Expect,
) -> Query<R> {
    select.projection.clear();
    select.projection.push(x.into_expr_node());
    Query::new(Statement::Select(select), expect)
}
