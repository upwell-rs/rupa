//! Correlated subqueries: selects that read the statement they are nested
//! in.

use std::marker::PhantomData;

use super::{ColumnQuery, ExistsQuery, in_query, rows_only};
use crate::builder::SelectBuilder;
use crate::builder::{and_filter, count_param};
use crate::entity::Entity;
use crate::expr::{ExprOps, InList, IntoExpr};
use crate::ir::{ExprNode, Select, Statement};
use crate::order::Order;
use crate::scope::{
    CorrelatesWith, Merge, Merged, ProjectedCorrelated, Within, WithinCorrelated,
    WithinCorrelatedGroup,
};
use crate::value::ScalarColumn;

impl<E: Entity> SelectBuilder<E> {
    /// Makes the select a subquery correlated with the statement it will
    /// be nested in, of scope `S`: `cond` reads that statement's columns
    /// through [`Column::outer`](crate::Column::outer).
    ///
    /// ```ignore
    /// select::<Author>().filter(exists(
    ///     select::<Book>().correlate(Book::AUTHOR_ID.eq(Author::ID.outer())),
    /// ))
    /// ```
    ///
    /// The result only goes in [`exists`](crate::subquery::exists),
    /// [`scalar`](crate::subquery::scalar) (after
    /// [`column`](CorrelatedSelect::column)) and `IN`, which then have
    /// scope `S`: a statement of another scope refuses them at compile
    /// time. A cursor set with [`after`](Self::after) is dropped.
    pub fn correlate<S>(
        mut self,
        cond: impl IntoExpr<bool, Scope: CorrelatesWith<E, S>>,
    ) -> CorrelatedSelect<E, S> {
        and_filter(&mut self.select.filter, cond.into_node());

        CorrelatedSelect {
            select: self.select,
            _p: PhantomData,
        }
    }
}

/// A select of `E` correlated with the statement it is nested in, of scope
/// `S`: [`SelectBuilder::correlate`]. It runs only nested, so it has no
/// `all` or `one`; [`exists`](crate::subquery::exists) takes it, and
/// [`column`](Self::column) makes it a value or an `IN` list.
#[derive(Debug, Clone)]
pub struct CorrelatedSelect<E, S> {
    select: Select,
    _p: PhantomData<fn() -> (E, S)>,
}

impl<E: Entity, S> CorrelatedSelect<E, S> {
    /// Adds a condition; repeated calls are ANDed. It reads columns of `E`
    /// and, through `.outer()`, of the enclosing statement.
    pub fn filter(mut self, cond: impl IntoExpr<bool, Scope: WithinCorrelated<E, S>>) -> Self {
        and_filter(&mut self.select.filter, cond.into_node());
        self
    }

    /// Adds a further condition on the enclosing statements' columns, ANDed
    /// like [`filter`](Self::filter). It may read other columns than the
    /// first one did: `.correlate(Book::AUTHOR_ID.eq(Author::ID.outer()))
    /// .correlate(Book::TITLE.eq(Shelf::LABEL.outer().outer()))` reads the
    /// statement one out and the one two out.
    pub fn correlate<T>(
        mut self,
        cond: impl IntoExpr<bool, Scope: CorrelatesWith<E, T>>,
    ) -> CorrelatedSelect<E, Merged<S, T>>
    where
        S: Merge<T>,
    {
        and_filter(&mut self.select.filter, cond.into_node());

        CorrelatedSelect {
            select: self.select,
            _p: PhantomData,
        }
    }

    /// Groups the rows by `key`, a column or expression of `E`; repeated
    /// calls add keys.
    pub fn group_by(mut self, key: impl ExprOps<Scope: Within<E>>) -> Self {
        self.select.group_by.push(key.into_expr_node());
        self
    }

    /// Adds a condition over each group; repeated calls are ANDed. It reads
    /// aggregates over `E`, grouping keys and the enclosing statement's
    /// columns.
    pub fn having(mut self, cond: impl IntoExpr<bool, Scope: WithinCorrelatedGroup<E, S>>) -> Self {
        and_filter(&mut self.select.having, cond.into_node());
        self
    }

    /// Adds a sort key; repeated calls sort by each in turn.
    pub fn order_by<X: ProjectedCorrelated<E, S>>(mut self, order: Order<X>) -> Self {
        self.select.order_by.push(order.into_ir());
        self
    }

    /// Yields at most `n` rows.
    pub fn limit(mut self, n: u64) -> Self {
        self.select.limit = Some(count_param(n));
        self
    }

    /// Skips the first `n` rows.
    pub fn offset(mut self, n: u64) -> Self {
        self.select.offset = Some(count_param(n));
        self
    }

    /// Selects `x` alone: a correlated query of one column, for
    /// [`scalar`](crate::subquery::scalar) and `IN`. `x` reads columns of
    /// `E`, aggregates over them, and the enclosing statement's columns.
    pub fn column<X>(mut self, x: X) -> CorrelatedColumn<X::Ty, S>
    where
        X: ExprOps<Scope: ProjectedCorrelated<E, S>>,
        X::Ty: ScalarColumn,
    {
        self.select.projection.clear();
        self.select.projection.push(x.into_expr_node());

        CorrelatedColumn {
            query: Statement::Select(self.select),
            _p: PhantomData,
        }
    }
}

impl<E: Entity, S> ExistsQuery for CorrelatedSelect<E, S> {
    type Scope = S;

    fn into_query(self) -> Statement {
        rows_only(self.select)
    }
}

/// A correlated query of one column of `T` values
/// ([`CorrelatedSelect::column`]), nested in a statement of scope `S`: the
/// operand of [`scalar`](crate::subquery::scalar) and the list of an `IN`.
#[derive(Debug, Clone)]
pub struct CorrelatedColumn<T, S> {
    query: Statement,
    _p: PhantomData<fn() -> (T, S)>,
}

impl<T: ScalarColumn, S> ColumnQuery for CorrelatedColumn<T, S> {
    type Value = T;
    type Scope = S;

    fn into_query(self) -> Statement {
        self.query
    }
}

impl<T: ScalarColumn, S> InList<T::Base> for CorrelatedColumn<T, S> {
    type Scope = S;

    fn into_in(self, expr: ExprNode, negated: bool) -> ExprNode {
        in_query(expr, self.query, negated)
    }
}
