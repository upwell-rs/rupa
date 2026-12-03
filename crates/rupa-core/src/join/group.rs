//! Grouping and aggregates on a join: `GROUP BY` and `HAVING` over the
//! sources, a single projected expression and `COUNT(*)`.

use crate::aggregate::{AggregateBuilder, count_all};
use crate::builder::{and_filter, single};
use crate::entity::FromRow;
use crate::expr::{Expr, ExprOps};
use crate::query::{Expect, Query, QueryResult};
use crate::scope::{ProjectedInJoin, WithinJoin, WithinJoinGroup};

use super::{JoinBuilder, Sources};

/// A `HAVING` condition on a join: a closure over the source handles `A`
/// returning a boolean expression over aggregates and grouping keys (see
/// [`WithinJoinGroup`]), the first source being `E`.
pub trait JoinHaving<A, E>: FnOnce(A) -> Expr<bool, <Self as JoinHaving<A, E>>::Scope> {
    /// The scope of the condition.
    type Scope: WithinJoinGroup<E>;
}

impl<F, A, E, S: WithinJoinGroup<E>> JoinHaving<A, E> for F
where
    F: FnOnce(A) -> Expr<bool, S>,
{
    type Scope = S;
}

impl<S: Sources, R: FromRow> JoinBuilder<S, R> {
    /// Groups the joined rows by a key over the sources; repeated calls add
    /// keys: `.group_by(|(book, author)| author.col(Author::ID))`. See
    /// [`SelectBuilder::group_by`](crate::builder::SelectBuilder::group_by).
    pub fn group_by<K>(mut self, key: impl FnOnce(S) -> K) -> Self
    where
        K: ExprOps<Scope: WithinJoin<S::First>>,
    {
        self.select
            .group_by
            .push(key(S::handles()).into_expr_node());
        self
    }

    /// Adds a condition over each group; repeated calls are ANDed:
    /// `.having(|(book, _)| count(book.col(Book::ID)).gt(5))`.
    pub fn having(mut self, cond: impl JoinHaving<S, S::First>) -> Self {
        and_filter(&mut self.select.having, cond(S::handles()).into_node());
        self
    }

    /// Selects one expression over the sources alone, one value per row
    /// (or per group when grouped). See
    /// [`SelectBuilder::column`](crate::builder::SelectBuilder::column).
    pub fn column<X>(self, x: impl FnOnce(S) -> X) -> Query<Vec<X::Ty>>
    where
        X: ExprOps<Scope: ProjectedInJoin<S::First>>,
        Vec<X::Ty>: QueryResult,
    {
        single(self.select, x(S::handles()), Expect::Many)
    }

    /// The number of joined rows, as `SELECT COUNT(*)`. Ordering, limit and
    /// offset are discarded; see
    /// [`SelectBuilder::count`](crate::builder::SelectBuilder::count).
    pub fn count(mut self) -> Query<i64> {
        self.select.order_by.clear();
        self.select.limit = None;
        self.select.offset = None;
        single(self.select, count_all(), Expect::ExactlyOne)
    }
}

impl<S: Sources, R: FromRow> JoinBuilder<S, R> {
    /// Groups the joined rows by the keys of `V`, a `#[derive(Aggregate)]`
    /// struct whose fields name columns of the joined entities, and
    /// selects its fields: one `V` per group. See
    /// [`SelectBuilder::aggregate`](crate::builder::SelectBuilder::aggregate).
    pub fn aggregate<V: FromRow>(self) -> AggregateBuilder<V, R, S> {
        AggregateBuilder::new(self.select)
    }
}
