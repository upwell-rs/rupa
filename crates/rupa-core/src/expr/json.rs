//! JSON in expressions: JSON columns, paths into them (`->`) and JSON
//! values bound as parameters, all typed `serde_json::Value`, which DSL
//! functions over JSON take. [`Json<T>`] columns are expressions of their
//! own type beside that.

use std::fmt;
use std::marker::PhantomData;

use super::in_list::in_list;
use super::ops::binary;
use super::{Expr, ExprOps, IntoExpr};
use crate::aggregate::Countable;
use crate::builder::ExcludedJson;
use crate::column::{Column, IsJson, JsonColumn, JsonKind};
use crate::ir::{BinOp, ColumnRef, ExprNode, PathSeg, UnOp};
use crate::scope::{Free, Merge, Merged, Unscoped};
use crate::value::{Json, ScalarColumn, SqlType};

impl IntoExpr<serde_json::Value> for serde_json::Value {
    type Scope = Free;

    fn into_node(self) -> ExprNode {
        ExprNode::Value(crate::value::Value::Json(self))
    }
}

impl IntoExpr<serde_json::Value> for &serde_json::Value {
    type Scope = Free;

    fn into_node(self) -> ExprNode {
        ExprNode::Value(crate::value::Value::Json(self.clone()))
    }
}

impl<S> IntoExpr<serde_json::Value> for Expr<serde_json::Value, S> {
    type Scope = S;

    fn into_node(self) -> ExprNode {
        Expr::into_node(self)
    }
}

impl<S> IntoExpr<serde_json::Value> for Expr<Option<serde_json::Value>, S> {
    type Scope = S;

    fn into_node(self) -> ExprNode {
        Expr::into_node(self)
    }
}

impl<E, T> IntoExpr<serde_json::Value> for Column<E, T, JsonKind> {
    type Scope = E;

    fn into_node(self) -> ExprNode {
        ExprNode::Column(self.column_ref())
    }
}

impl<S> IntoExpr<serde_json::Value> for JsonPath<S> {
    type Scope = S;

    fn into_node(self) -> ExprNode {
        self.node(false)
    }
}

/// Binds any serializable value as a JSON parameter.
pub fn json<T: serde::Serialize>(value: &T) -> Expr<serde_json::Value, Free> {
    Expr::from_node(ExprNode::Value(crate::value::Value::Json(
        serde_json::to_value(value).expect("JSON parameter failed to serialize"),
    )))
}

impl<E, T, K> Column<E, T, K> {
    /// Starts a JSON path at key `key`. Only available on JSON columns.
    pub fn path(self, key: &'static str) -> JsonPath<E>
    where
        K: IsJson,
    {
        JsonPath {
            column: self.column_ref(),
            path: vec![PathSeg::Key(key)],
            _s: PhantomData,
        }
    }
}

// A separate impl so these don't shadow `ExprOps` on scalar columns.
impl<E, T> Column<E, T, JsonKind> {
    /// SQL `NULL` test (not JSON `null`).
    pub fn is_null(self) -> Expr<bool, E> {
        Expr::from_node(ExprNode::Unary(
            UnOp::IsNull,
            Box::new(ExprNode::Column(self.column_ref())),
        ))
    }

    /// SQL `NOT NULL` test (JSON `null` is not SQL `NULL`).
    pub fn is_not_null(self) -> Expr<bool, E> {
        Expr::from_node(ExprNode::Unary(
            UnOp::IsNotNull,
            Box::new(ExprNode::Column(self.column_ref())),
        ))
    }
}

/// A path into a JSON column of scope `S`. Missing keys yield SQL `NULL`,
/// so every projection out of a path is nullable.
pub struct JsonPath<S = Unscoped> {
    column: ColumnRef,
    path: Vec<PathSeg>,
    _s: PhantomData<fn() -> S>,
}

impl<S> Clone for JsonPath<S> {
    fn clone(&self) -> Self {
        Self {
            column: self.column,
            path: self.path.clone(),
            _s: PhantomData,
        }
    }
}

impl<S> fmt::Debug for JsonPath<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JsonPath")
            .field("column", &self.column)
            .field("path", &self.path)
            .finish()
    }
}

impl<S> PartialEq for JsonPath<S> {
    fn eq(&self, other: &Self) -> bool {
        self.column == other.column && self.path == other.path
    }
}

impl<S> JsonPath<S> {
    /// Descends into object key `key`.
    pub fn key(mut self, key: &'static str) -> Self {
        self.path.push(PathSeg::Key(key));
        self
    }

    /// Descends into array element `index`.
    pub fn index(mut self, index: u32) -> Self {
        self.path.push(PathSeg::Index(index));
        self
    }

    /// The value at this path as text.
    pub fn text(self) -> Expr<Option<String>, S> {
        Expr::from_node(self.node(true))
    }

    /// The value at this path as JSON.
    pub fn json(self) -> Expr<Option<serde_json::Value>, S> {
        Expr::from_node(self.node(false))
    }

    /// The value at this path, cast to a scalar SQL type.
    pub fn cast<T: ScalarColumn>(self) -> Expr<Option<T::Base>, S> {
        Expr::from_node(ExprNode::Cast(Box::new(self.node(true)), T::SQL_TYPE))
    }

    fn node(self, as_text: bool) -> ExprNode {
        ExprNode::JsonPath {
            column: self.column,
            path: self.path,
            as_text,
        }
    }

    /// The value at this path as type `B`: text for text, a cast otherwise.
    fn scalar_node<B: ScalarColumn>(self) -> ExprNode {
        let text = self.node(true);
        if B::SQL_TYPE == SqlType::Text {
            text
        } else {
            ExprNode::Cast(Box::new(text), B::SQL_TYPE)
        }
    }

    /// `path <op> value`, reading the path as the value's type. The value's
    /// type decides (via `IntoExpr<B>`), not a guess: `&str` compares as text,
    /// `bool` as a boolean cast, and so on.
    pub fn compare<B: ScalarColumn, V: IntoExpr<B>>(
        self,
        op: BinOp,
        value: V,
    ) -> Expr<bool, Merged<S, V::Scope>>
    where
        S: Merge<V::Scope>,
    {
        binary(op, self.scalar_node::<B>(), value.into_node())
    }

    /// `path IN (..)`, reading the path as the items' type.
    pub fn is_in<B: ScalarColumn, I>(
        self,
        items: I,
    ) -> Expr<bool, Merged<S, <I::Item as IntoExpr<B>>::Scope>>
    where
        I: IntoIterator,
        I::Item: IntoExpr<B>,
        S: Merge<<I::Item as IntoExpr<B>>::Scope>,
    {
        in_list(self.scalar_node::<B>(), items, false)
    }

    /// `path ->> .. LIKE pattern`.
    pub fn like<P: IntoExpr<String>>(self, pattern: P) -> Expr<bool, Merged<S, P::Scope>>
    where
        S: Merge<P::Scope>,
    {
        binary(BinOp::Like, self.node(true), pattern.into_node())
    }

    /// Whether the path is missing or JSON `null` (SQL `NULL` under `->>`).
    pub fn is_null(self) -> Expr<bool, S> {
        Expr::from_node(ExprNode::Unary(UnOp::IsNull, Box::new(self.node(true))))
    }
}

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
