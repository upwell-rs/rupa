//! [`Json<T>`] columns as expressions of their own type, beside the
//! `serde_json::Value` every JSON column is an expression of.

use super::{Expr, ExprOps, IntoExpr};
use crate::aggregate::Countable;
use crate::builder::ExcludedJson;
use crate::column::{Column, JsonColumn, JsonKind};
use crate::ir::ExprNode;
use crate::value::Json;

/// Implements [`IntoExpr`] and [`ExprOps`] for a JSON column, or the row
/// proposed for one, `$operand`, whose type `$t` is a column type itself.
/// Its values are not [`Comparable`](crate::value::Comparable), so it takes
/// no comparison.
macro_rules! json_exprs {
    ($($operand:ty: $t:ty),+ $(,)?) => {$(
        #[diagnostic::do_not_recommend]
        impl<E, T: JsonColumn> IntoExpr<Json<T>> for $operand {
            type Scope = E;

            fn into_node(self) -> ExprNode {
                self.into_counted()
            }
        }

        #[diagnostic::do_not_recommend]
        impl<E, T: JsonColumn> ExprOps for $operand {
            type Ty = $t;
            type Scope = E;
        }
    )+};
}

json_exprs! {
    Column<E, Json<T>, JsonKind>: Json<T>,
    Column<E, Option<Json<T>>, JsonKind>: Option<Json<T>>,
    ExcludedJson<E, Json<T>>: Json<T>,
    ExcludedJson<E, Option<Json<T>>>: Option<Json<T>>,
}

impl<E, T: JsonColumn> From<ExcludedJson<E, Json<T>>> for Expr<Json<T>, E> {
    fn from(excluded: ExcludedJson<E, Json<T>>) -> Self {
        Self::from_node(excluded.into_counted())
    }
}

impl<E, T: JsonColumn> From<ExcludedJson<E, Option<Json<T>>>> for Expr<Option<Json<T>>, E> {
    fn from(excluded: ExcludedJson<E, Option<Json<T>>>) -> Self {
        Self::from_node(excluded.into_counted())
    }
}
