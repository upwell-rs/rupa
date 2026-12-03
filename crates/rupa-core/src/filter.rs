//! Reusable filters: a struct of criteria, each adding a condition.
//!
//! `#[derive(Filter)]` (in `rupa`) implements the traits here for a struct
//! whose fields are each mapped to a column with an explicit operator. A
//! plain field is required and always adds its condition; an `Option`
//! field adds it when set and nothing when `None`. The conditions are
//! ANDed, and a filter that adds none is no condition at all: `TRUE`,
//! which every builder leaves out of the `WHERE` clause.
//!
//! - [`Filter`]: a filter over one entity's columns. It is a boolean
//!   expression ([`IntoExpr<bool>`]), so it composes with other conditions
//!   (`filter.condition().and(..)`) and goes straight into
//!   `select::<E>().filter(&filter)`.
//! - [`JoinFilter`]: the same filter over a join's sources, by entity type.
//!   Every derived filter implements it, and a filter with fields of other
//!   entities implements only it: such a filter needs those entities joined.
//!
//! An empty filter is `TRUE`, so `filter || other` with no field set
//! matches every row, as an empty `AND` does.

use crate::expr::{Expr, IntoExpr};
use crate::ir::{BinOp, ExprNode};
use crate::scope::{InJoin, Within, WithinJoin};
use crate::value::Value;

/// A reusable filter over the columns of one table, its [`Scope`](Self::Scope):
/// usually `#[derive(Filter)]` on a struct of criteria.
///
/// `&F` is an [`IntoExpr<bool>`] of the same scope, so a statement on that
/// table takes it as a condition.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a filter over one table",
    note = "derive `Filter` for a struct of criteria; a filter with fields of joined entities works only in a query with those joins"
)]
pub trait Filter {
    /// The table the filter reads.
    type Scope;

    /// The conditions of the required and set fields, ANDed; `TRUE` when
    /// there are none.
    fn condition(&self) -> Expr<bool, Self::Scope>;
}

impl<F: Filter + ?Sized> Filter for &F {
    type Scope = F::Scope;

    fn condition(&self) -> Expr<bool, Self::Scope> {
        F::condition(self)
    }
}

impl<F: Filter + ?Sized> IntoExpr<bool> for &F {
    type Scope = F::Scope;

    fn into_node(self) -> ExprNode {
        self.condition().into_node()
    }
}

/// A reusable filter over a join's sources `S`: each of its columns is read
/// from the one source of its entity. `I` is the position of each entity
/// among the sources, inferred by the compiler.
///
/// A join's builder takes it with
/// [`filter_by`](crate::JoinBuilder::filter_by); a joined `#[query]` with
/// `filter = $param`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a filter over these join sources",
    note = "derive `Filter` for it; every entity its fields read must be a source of the join, once"
)]
pub trait JoinFilter<S, I> {
    /// The conditions of the set fields over `sources`, ANDed; `TRUE` when
    /// none is set.
    fn condition_over(&self, sources: &S) -> Expr<bool, InJoin>;
}

impl<F: JoinFilter<S, I> + ?Sized, S, I> JoinFilter<S, I> for &F {
    fn condition_over(&self, sources: &S) -> Expr<bool, InJoin> {
        F::condition_over(self, sources)
    }
}

/// The condition that holds for every row: what an empty filter is.
pub(crate) fn always() -> ExprNode {
    ExprNode::Param(Value::Bool(true))
}

/// Whether `node` is [`always`]: no condition at all.
pub(crate) fn is_always(node: &ExprNode) -> bool {
    matches!(node, ExprNode::Param(Value::Bool(true)))
}

/// The conditions of a filter's set fields, ANDed as they are added. Used
/// by generated code; not public API.
#[doc(hidden)]
#[derive(Debug, Default)]
pub struct Conditions(Option<ExprNode>);

impl Conditions {
    /// No condition yet.
    pub fn new() -> Self {
        Self(None)
    }

    /// ANDs `node` onto the conditions. An empty filter's `TRUE` adds
    /// nothing.
    pub fn and(&mut self, node: ExprNode) {
        if is_always(&node) {
            return;
        }

        self.0 = Some(match self.0.take() {
            None => node,
            Some(prev) => ExprNode::Binary(BinOp::And, Box::new(prev), Box::new(node)),
        });
    }

    /// The ANDed conditions, `TRUE` when there are none.
    pub fn finish<S>(self) -> Expr<bool, S> {
        Expr::from_node(self.0.unwrap_or_else(always))
    }
}

/// `condition`'s node, checked to read only columns of `E`. Used by
/// generated code; not public API.
#[doc(hidden)]
pub fn within<E, C: IntoExpr<bool, Scope: Within<E>>>(condition: C) -> ExprNode {
    condition.into_node()
}

/// `condition`'s node, checked to be a condition a join whose first source
/// is `E` accepts. Used by generated code; not public API.
#[doc(hidden)]
pub fn within_join<E, C: IntoExpr<bool, Scope: WithinJoin<E>>>(condition: C) -> ExprNode {
    condition.into_node()
}

#[cfg(test)]
mod tests;
