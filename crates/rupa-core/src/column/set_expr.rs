//! [`SetExpr`]: what `set_expr` and an upsert's assignment write to a column.

use super::{Column, JsonColumn, JsonKind, Scalar};
use crate::aggregate::Countable;
use crate::builder::ExcludedJson;
use crate::expr::{Expr, IntoExpr};
use crate::ir::ExprNode;
use crate::prepared::Placeholder;
use crate::scope::Free;
use crate::value::{Json, ScalarColumn, Value};

/// An expression [`UpdateBuilder::set_expr`](crate::builder::UpdateBuilder::set_expr)
/// and [`Column::to`] write to a field of type `T`, stored as kind `K`.
///
/// A scalar column takes every [`IntoExpr`] of its base type. A JSON column,
/// of a `Json<T>` field or one marked `#[column(json)]`, takes what is known
/// to be a JSON document of its field's type:
///
/// - a value of the field's type, by value or by reference;
/// - another JSON column of that type, or [`excluded`](crate::excluded) of one;
/// - an expression or a [`Placeholder`] of type `Json<T>`, for a marked `T`
///   too: `set_expr(User::PREFS, bind(Json(prefs)))`. For a
///   `serde_json::Value` field their type is `serde_json::Value` itself, or
///   `Json` of it.
///
/// An expression of a plain `T` is none of these. A `String` in SQL is text,
/// also where the column is a `#[column(json)] note: String`, which stores
/// the JSON string `"text"`.
///
/// An `Option` around the type on either side doesn't matter, as for scalar
/// columns: the database refuses a `NULL` written to a column that doesn't
/// admit it.
///
/// A generic function that passes its argument on to a JSON column bounds it
/// by `SetExpr<T, JsonKind>`: such a column takes the types above only, and
/// not whatever implements `IntoExpr<Json<T>>`.
#[diagnostic::on_unimplemented(
    message = "a column of type `{T}` can't be set to a `{Self}`",
    label = "expected a `{T}` value, column or expression",
    note = "a JSON column takes values and columns of its field's own type: `Json<T>` for a `Json<T>` field, the plain `T` for one marked `#[column(json)]`",
    note = "an expression or a placeholder written to a JSON column has the type `Json<T>`, as in `bind(Json(value))`, for a marked `T` too"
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

/// Implements [`SetExpr`] for a JSON column of type `$from`, and the row
/// proposed for one, written to a JSON column of type `$to`.
macro_rules! from_columns {
    ($($from:ty => $to:ty),+ $(,)?) => {$(
        #[diagnostic::do_not_recommend]
        impl<F, T> SetExpr<$to, JsonKind> for Column<F, $from, JsonKind> {
            type Scope = F;

            fn node_for<E>(self, _column: &Column<E, $to, JsonKind>) -> ExprNode {
                ExprNode::Column(self.column_ref())
            }
        }

        #[diagnostic::do_not_recommend]
        impl<F, T> SetExpr<$to, JsonKind> for ExcludedJson<F, $from> {
            type Scope = F;

            fn node_for<E>(self, _column: &Column<E, $to, JsonKind>) -> ExprNode {
                self.into_counted()
            }
        }
    )+};
}

from_columns! {
    T => T,
    Option<T> => T,
    T => Option<T>,
}

/// A type whose expressions are always JSON documents, and ones a JSON column
/// of type `T` stores. A plain `T` is not one: its expression may be a
/// scalar. Named by no public path.
pub trait DocumentOf<T> {}

/// Implements [`DocumentOf`] for a type and an `Option` of it, for JSON
/// columns of each type `$to` and an `Option` of it.
macro_rules! documents {
    ($([$($param:ident)?] $from:ty => $to:ty),+ $(,)?) => {$(
        impl<$($param)?> DocumentOf<$to> for $from {}

        impl<$($param)?> DocumentOf<Option<$to>> for $from {}

        impl<$($param)?> DocumentOf<$to> for Option<$from> {}

        impl<$($param)?> DocumentOf<Option<$to>> for Option<$from> {}
    )+};
}

documents! {
    [T] Json<T> => Json<T>,
    [T] Json<T> => T,
    [] serde_json::Value => serde_json::Value,
}

/// A document given by reference, as the argument of a placeholder may be.
impl<T, D: DocumentOf<T>> DocumentOf<T> for &D {}

#[diagnostic::do_not_recommend]
impl<T, D: DocumentOf<T>, S> SetExpr<T, JsonKind> for Expr<D, S> {
    type Scope = S;

    fn node_for<E>(self, _column: &Column<E, T, JsonKind>) -> ExprNode {
        self.into_node()
    }
}

/// The slot is bound as `D` alone says ([`Bind`](crate::prepared::Bind)),
/// which for these types is always a document.
#[diagnostic::do_not_recommend]
impl<T, D: DocumentOf<T>> SetExpr<T, JsonKind> for Placeholder<D> {
    type Scope = Free;

    fn node_for<E>(self, _column: &Column<E, T, JsonKind>) -> ExprNode {
        ExprNode::Param(self.slot())
    }
}

#[cfg(test)]
mod tests;
