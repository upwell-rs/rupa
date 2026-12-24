//! What stands where an expression of a type is expected: expressions,
//! column handles and plain values.

use super::Expr;
use crate::column::{Column, Scalar};
use crate::ir::ExprNode;
use crate::scope::Free;
use crate::value::ScalarColumn;

/// Anything usable where an expression of type `T` is expected: expressions,
/// scalar column handles, and plain Rust values (bound as parameters).
///
/// Each carries its [scope](crate::scope): a column its relation, a value
/// [`Free`], an expression its own.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be used as an expression of type `{T}`",
    label = "expected a `{T}` value, column or expression"
)]
pub trait IntoExpr<T> {
    /// The table the expression reads.
    type Scope;

    /// The IR node: a column, an expression, or the value bound as a
    /// parameter.
    fn into_node(self) -> ExprNode;
}

impl<T: ScalarColumn, S> IntoExpr<T::Base> for Expr<T, S> {
    type Scope = S;

    fn into_node(self) -> ExprNode {
        Expr::into_node(self)
    }
}

impl<E, T: ScalarColumn> IntoExpr<T::Base> for Column<E, T, Scalar> {
    type Scope = E;

    fn into_node(self) -> ExprNode {
        ExprNode::Column(self.column_ref())
    }
}

impl<T: ScalarColumn> IntoExpr<T> for T {
    type Scope = Free;

    fn into_node(self) -> ExprNode {
        ExprNode::Value(self.into_value())
    }
}

impl<T: ScalarColumn> IntoExpr<T> for &T {
    type Scope = Free;

    fn into_node(self) -> ExprNode {
        ExprNode::Value(self.to_value())
    }
}

impl IntoExpr<String> for &str {
    type Scope = Free;

    fn into_node(self) -> ExprNode {
        ExprNode::Value(crate::value::Value::Text(self.to_owned()))
    }
}

/// A comparison's right-hand operand for a column or expression of type `T`:
/// everything that is an [`IntoExpr<T>`], plus plain text for bounded text
/// and plain bytes for bounded bytes (`Post::SLUG.eq("x")`).
///
/// Comparing never stores the operand, so it is not held to the column's
/// length: a longer value simply matches nothing. Writes (`set_expr`, values)
/// still take [`IntoExpr`], so a bounded column is only ever written with a
/// value that was checked when it was constructed.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be compared with an expression of type `{T}`",
    label = "expected a `{T}` value, column or expression"
)]
pub trait IntoOperand<T> {
    /// The table the operand reads.
    type Scope;

    /// The IR node of the operand.
    fn into_operand(self) -> ExprNode;
}

impl<T, X: IntoExpr<T>> IntoOperand<T> for X {
    type Scope = X::Scope;

    fn into_operand(self) -> ExprNode {
        self.into_node()
    }
}

/// Binds a value as a parameter expression.
pub fn bind<T: ScalarColumn>(v: T) -> Expr<T, Free> {
    Expr::from_node(ExprNode::Value(v.into_value()))
}
