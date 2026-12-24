//! [`IntoCondition`], what is usable as a boolean condition.

use super::Expr;
use crate::column::{Column, Scalar};
use crate::ir::ExprNode;
use crate::value::ScalarColumn;

/// Things usable as a boolean condition: boolean expressions and boolean
/// scalar columns (`filter = active`).
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a boolean condition",
    note = "conditions are comparisons, `&&`/`||`/`!` of conditions, or boolean columns"
)]
pub trait IntoCondition {
    /// The table the condition reads.
    type Scope;

    /// The condition as a boolean expression.
    fn into_condition(self) -> Expr<bool, Self::Scope>;
}

impl<T: ScalarColumn<Base = bool>, S> IntoCondition for Expr<T, S> {
    type Scope = S;

    fn into_condition(self) -> Expr<bool, S> {
        Expr::from_node(self.into_node())
    }
}

impl<E, T: ScalarColumn<Base = bool>> IntoCondition for Column<E, T, Scalar> {
    type Scope = E;

    fn into_condition(self) -> Expr<bool, E> {
        Expr::from_node(ExprNode::Column(self.column_ref()))
    }
}
