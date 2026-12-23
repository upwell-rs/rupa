//! The right-hand side of `IN`: a list of operands, or a query of one
//! column.

use super::ops::{Base, operand};
use super::{Expr, ExprOps, IntoOperand};
use crate::ir::ExprNode;
use crate::query::Query;
use crate::scope::{Free, Merge, Merged};
use crate::subquery::in_query;
use crate::value::{Comparable, ScalarColumn};

/// The right-hand side of `IN` for an operand of base type `B`: a list of
/// operands (any [`IntoIterator`] of [`IntoOperand<B>`]), or a query of one
/// column of `B` values ([`ColumnQuery`](crate::subquery::ColumnQuery)).
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be the list of an `IN` over `{B}`",
    label = "expected a list of `{B}` values, or a query of one `{B}` column",
    note = "a subquery selects one column of the tested type: `select::<E>().column(E::FIELD)`"
)]
pub trait InList<B> {
    /// What the list reads: its items' scope, or the query's.
    type Scope;

    /// `expr IN (..)` over this list, `NOT IN` when `negated`.
    fn into_in(self, expr: ExprNode, negated: bool) -> ExprNode;
}

impl<B, I> InList<B> for I
where
    I: IntoIterator,
    I::Item: IntoOperand<B>,
{
    type Scope = <I::Item as IntoOperand<B>>::Scope;

    fn into_in(self, expr: ExprNode, negated: bool) -> ExprNode {
        in_list::<B, I, ()>(expr, self, negated).into_node()
    }
}

impl<T: ScalarColumn> InList<T::Base> for Query<Vec<T>> {
    type Scope = Free;

    fn into_in(self, expr: ExprNode, negated: bool) -> ExprNode {
        in_query(expr, self.into_statement(), negated)
    }
}

/// The scope of an `IN` list's items, tested against `X`.
type ItemScope<I, X> = <<I as IntoIterator>::Item as IntoOperand<Base<<X as ExprOps>::Ty>>>::Scope;

/// `expr IN (items..)` over a list only: what `#[derive(Filter)]`'s
/// `is_in` generates, so an item of the wrong type is reported at the
/// field rather than through [`InList`]. Not public API.
#[doc(hidden)]
pub fn in_items<X, I>(expr: X, items: I) -> Expr<bool, Merged<X::Scope, ItemScope<I, X>>>
where
    X: ExprOps,
    I: IntoIterator,
    I::Item: IntoOperand<Base<X::Ty>>,
    Base<X::Ty>: Comparable,
    X::Scope: Merge<ItemScope<I, X>>,
{
    in_list::<Base<X::Ty>, I, _>(operand(expr), items, false)
}

pub(super) fn in_list<B, I, S>(expr: ExprNode, items: I, negated: bool) -> Expr<bool, S>
where
    I: IntoIterator,
    I::Item: IntoOperand<B>,
{
    let list = items.into_iter().map(IntoOperand::into_operand).collect();
    Expr::from_node(ExprNode::In {
        expr: Box::new(expr),
        list,
        negated,
    })
}
