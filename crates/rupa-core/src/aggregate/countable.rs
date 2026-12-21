//! [`Countable`]: what `count` takes.

use super::CountAll;
use crate::column::Column;
use crate::expr::Expr;
use crate::ir::ExprNode;
use crate::scope::{Agg, Free};

/// What [`count`](super::count) takes: every column, JSON columns of either
/// form included, and every expression. Counting only tests for `NULL`, so it
/// needs no comparison of the values; [`ExprOps`](crate::ExprOps) has this as
/// its supertrait, and an operand of your own implements both.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be counted",
    label = "not a column or an expression",
    note = "`count` takes a column or an expression; `count_all()` counts rows"
)]
pub trait Countable: Sized {
    /// The table the operand reads.
    type Counted;

    /// The IR node of the operand.
    fn into_counted(self) -> ExprNode;
}

impl<E, T, K> Countable for Column<E, T, K> {
    type Counted = E;

    fn into_counted(self) -> ExprNode {
        ExprNode::Column(self.column_ref())
    }
}

impl<T, S> Countable for Expr<T, S> {
    type Counted = S;

    fn into_counted(self) -> ExprNode {
        self.into_node()
    }
}

impl Countable for CountAll {
    type Counted = Agg<Free>;

    fn into_counted(self) -> ExprNode {
        self.expr().into_node()
    }
}
