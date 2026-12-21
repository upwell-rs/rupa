//! [`SetExpr`]: what `set_expr` and an upsert's assignment write to a column.

use super::{Column, JsonColumn, JsonKind, Scalar};
use crate::expr::{Expr, IntoExpr};
use crate::ir::ExprNode;
use crate::prepared::Placeholder;
use crate::scope::Free;
use crate::value::{ScalarColumn, Value};

/// An expression [`UpdateBuilder::set_expr`](crate::builder::UpdateBuilder::set_expr)
/// and [`Column::to`] write to a field of type `T`, stored as kind `K`.
///
/// A scalar column takes every [`IntoExpr`] of its base type. A JSON column,
/// of a `Json<T>` field or one marked `#[column(json)]`, takes the documents
/// of its field's type: another column, an expression, a [`Placeholder`] or
/// a value, by value or by reference. An `Option` around the type on either
/// side doesn't matter, as for scalar columns: the database refuses a `NULL`
/// written to a column that doesn't admit it.
///
/// Rust can't tell a `Json<T>` field from a marked one here, so a JSON column
/// takes these types only, and not whatever implements `IntoExpr<Json<T>>`:
/// a generic function that passes its argument on bounds it by
/// `SetExpr<Json<T>, JsonKind>`.
#[diagnostic::on_unimplemented(
    message = "a column of type `{T}` can't be set to a `{Self}`",
    label = "expected a `{T}` value, column or expression",
    note = "a JSON column takes its field's own type: `Json<T>` for a `Json<T>` field, the plain `T` for one marked `#[column(json)]`"
)]
pub trait SetExpr<T, K> {
    /// The table the expression reads.
    type Scope;

    /// The IR node of the expression, a value encoded as `column` stores it.
    fn node_for<E>(self, column: &Column<E, T, K>) -> ExprNode;
}

impl<T: ScalarColumn, X: IntoExpr<T::Base>> SetExpr<T, Scalar> for X {
    type Scope = X::Scope;

    fn node_for<E>(self, _column: &Column<E, T, Scalar>) -> ExprNode {
        self.into_node()
    }
}

/// A document of the field's own type.
impl<T: JsonColumn> SetExpr<T, JsonKind> for T {
    type Scope = Free;

    fn node_for<E>(self, column: &Column<E, T, JsonKind>) -> ExprNode {
        ExprNode::Value(column.encode(&self))
    }
}

/// The field's own type, borrowed.
#[diagnostic::do_not_recommend]
impl<T: JsonColumn> SetExpr<T, JsonKind> for &T {
    type Scope = Free;

    fn node_for<E>(self, column: &Column<E, T, JsonKind>) -> ExprNode {
        ExprNode::Value(column.encode(self))
    }
}

/// A document for a nullable column.
#[diagnostic::do_not_recommend]
impl<T: JsonColumn> SetExpr<Option<T>, JsonKind> for T {
    type Scope = Free;

    fn node_for<E>(self, column: &Column<E, Option<T>, JsonKind>) -> ExprNode {
        ExprNode::Value(column.encode(&Some(self)))
    }
}

/// A borrowed document for a nullable column.
#[diagnostic::do_not_recommend]
impl<T: JsonColumn> SetExpr<Option<T>, JsonKind> for &T {
    type Scope = Free;

    fn node_for<E>(self, _column: &Column<E, Option<T>, JsonKind>) -> ExprNode {
        ExprNode::Value(document(self))
    }
}

/// The value a JSON column stores for `document`.
fn document<T: JsonColumn>(document: &T) -> Value {
    <super::JsonCodec<T> as super::Codec<T>>::encode(document)
}

/// Implements [`SetExpr`] for a JSON column or expression of type `$from`,
/// written to a JSON column of type `$to`.
macro_rules! json_sources {
    ($($from:ty => $to:ty),+ $(,)?) => {$(
        #[diagnostic::do_not_recommend]
        impl<F, T> SetExpr<$to, JsonKind> for Column<F, $from, JsonKind> {
            type Scope = F;

            fn node_for<E>(self, _column: &Column<E, $to, JsonKind>) -> ExprNode {
                ExprNode::Column(self.column_ref())
            }
        }

        #[diagnostic::do_not_recommend]
        impl<T, S> SetExpr<$to, JsonKind> for Expr<$from, S> {
            type Scope = S;

            fn node_for<E>(self, _column: &Column<E, $to, JsonKind>) -> ExprNode {
                self.into_node()
            }
        }
    )+};
}

json_sources! {
    T => T,
    Option<T> => T,
    T => Option<T>,
}

#[diagnostic::do_not_recommend]
impl<T, A: SetExpr<T, JsonKind>> SetExpr<T, JsonKind> for Placeholder<A> {
    type Scope = A::Scope;

    fn node_for<E>(self, _column: &Column<E, T, JsonKind>) -> ExprNode {
        ExprNode::Param(self.slot())
    }
}

#[cfg(test)]
mod tests;
