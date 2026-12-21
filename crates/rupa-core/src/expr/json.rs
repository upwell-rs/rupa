//! [`Json<T>`] columns as expressions of their own type, beside the
//! `serde_json::Value` every JSON column is an expression of.

use super::{ExprOps, IntoExpr};
use crate::column::{Column, JsonColumn, JsonKind};
use crate::ir::ExprNode;
use crate::value::Json;

/// Implements [`IntoExpr`] and [`ExprOps`] for JSON columns whose type is a
/// column type itself. Their values are not
/// [`Comparable`](crate::value::Comparable), so they take no comparison.
macro_rules! json_column_exprs {
    ($($t:ty),+ $(,)?) => {$(
        #[diagnostic::do_not_recommend]
        impl<E, T: JsonColumn> IntoExpr<Json<T>> for Column<E, $t, JsonKind> {
            type Scope = E;

            fn into_node(self) -> ExprNode {
                ExprNode::Column(self.column_ref())
            }
        }

        #[diagnostic::do_not_recommend]
        impl<E, T: JsonColumn> ExprOps for Column<E, $t, JsonKind> {
            type Ty = $t;
            type Scope = E;

            fn into_expr_node(self) -> ExprNode {
                ExprNode::Column(self.column_ref())
            }
        }
    )+};
}

json_column_exprs!(Json<T>, Option<Json<T>>);
