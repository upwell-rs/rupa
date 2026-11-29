//! Typed expressions over the untyped IR.
//!
//! `Expr<T>` is an [`ExprNode`] tagged with the Rust type it evaluates to.
//! Comparisons take `impl IntoExpr<Base>` where `Base` is the column type with
//! nullability stripped (`i64` for both `i64` and `Option<i64>`). That way a
//! parameter's type is checked against its column by the compiler.

use std::fmt;
use std::marker::PhantomData;
use std::ops::Not;

use crate::column::{Column, IsJson, JsonKind, Scalar};
use crate::ir::{BinOp, ColumnRef, DslCall, DslFnDef, ExprNode, OrderBy, PathSeg, UnOp};
use crate::value::{Comparable, ScalarColumn, SqlType, Text};

/// A typed expression: an IR node that evaluates to `T`. Built from
/// columns, bound values and operators; it never contains SQL text.
pub struct Expr<T> {
    node: ExprNode,
    _t: PhantomData<fn() -> T>,
}

impl<T> Clone for Expr<T> {
    fn clone(&self) -> Self {
        Self::from_node(self.node.clone())
    }
}

impl<T> fmt::Debug for Expr<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.node.fmt(f)
    }
}

impl<T> Expr<T> {
    /// Wraps an untyped node. The caller asserts it evaluates to `T`; intended
    /// for DSL function authors and generated code.
    pub fn from_node(node: ExprNode) -> Self {
        Self {
            node,
            _t: PhantomData,
        }
    }

    /// The untyped IR node.
    pub fn node(&self) -> &ExprNode {
        &self.node
    }

    /// The untyped IR node, by value.
    pub fn into_node(self) -> ExprNode {
        self.node
    }

    /// Infix operator. `op` is static source text; operands are expressions
    /// (and therefore bound parameters when they carry data).
    pub fn raw_op<A, B>(op: &'static str, lhs: Expr<A>, rhs: Expr<B>) -> Self {
        Self::from_node(ExprNode::RawOp(op, Box::new(lhs.node), Box::new(rhs.node)))
    }

    /// SQL function call by static name.
    pub fn call<A, const N: usize>(name: &'static str, args: [Expr<A>; N]) -> Self {
        Self::from_node(ExprNode::Call(
            name,
            args.into_iter().map(Expr::into_node).collect(),
        ))
    }

    /// Un-lowered DSL function call; lowered per dialect at render time.
    pub fn dsl(def: &'static DslFnDef, args: Vec<ExprNode>) -> Self {
        Self::from_node(ExprNode::Dsl(DslCall { def, args }))
    }
}

/// Anything usable where an expression of type `T` is expected: expressions,
/// scalar column handles, and plain Rust values (bound as parameters).
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be used as an expression of type `{T}`",
    label = "expected a `{T}` value, column or expression"
)]
pub trait IntoExpr<T> {
    /// The IR node: a column, an expression, or the value bound as a
    /// parameter.
    fn into_node(self) -> ExprNode;
}

impl<T: ScalarColumn> IntoExpr<T::Base> for Expr<T> {
    fn into_node(self) -> ExprNode {
        self.node
    }
}

impl<E, T: ScalarColumn> IntoExpr<T::Base> for Column<E, T, Scalar> {
    fn into_node(self) -> ExprNode {
        ExprNode::Column(self.column_ref())
    }
}

impl<T: ScalarColumn> IntoExpr<T> for T {
    fn into_node(self) -> ExprNode {
        ExprNode::Param(self.to_value())
    }
}

impl<T: ScalarColumn> IntoExpr<T> for &T {
    fn into_node(self) -> ExprNode {
        ExprNode::Param(self.to_value())
    }
}

impl IntoExpr<String> for &str {
    fn into_node(self) -> ExprNode {
        ExprNode::Param(crate::value::Value::Text(self.to_owned()))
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
    /// The IR node of the operand.
    fn into_operand(self) -> ExprNode;
}

impl<T, X: IntoExpr<T>> IntoOperand<T> for X {
    fn into_operand(self) -> ExprNode {
        self.into_node()
    }
}

// JSON expressions are typed `serde_json::Value`: JSON columns, JSON paths
// (`->`), and JSON values bound as parameters. DSL functions over JSON
// (containment, key tests) take `impl IntoExpr<serde_json::Value>`.

impl IntoExpr<serde_json::Value> for serde_json::Value {
    fn into_node(self) -> ExprNode {
        ExprNode::Param(crate::value::Value::Json(self))
    }
}

impl IntoExpr<serde_json::Value> for &serde_json::Value {
    fn into_node(self) -> ExprNode {
        ExprNode::Param(crate::value::Value::Json(self.clone()))
    }
}

impl IntoExpr<serde_json::Value> for Expr<serde_json::Value> {
    fn into_node(self) -> ExprNode {
        self.node
    }
}

impl IntoExpr<serde_json::Value> for Expr<Option<serde_json::Value>> {
    fn into_node(self) -> ExprNode {
        self.node
    }
}

impl<E, T> IntoExpr<serde_json::Value> for Column<E, T, JsonKind> {
    fn into_node(self) -> ExprNode {
        ExprNode::Column(self.column_ref())
    }
}

impl IntoExpr<serde_json::Value> for JsonPath {
    fn into_node(self) -> ExprNode {
        self.node(false)
    }
}

/// A type [`ExprOps::cast`] casts text to: [`VarChar<N>`](crate::VarChar),
/// so a text expression gets a length MySQL can index.
#[diagnostic::on_unimplemented(
    message = "text cannot be cast to `{Self}`",
    note = "text casts to `VarChar<N>`"
)]
pub trait CastTarget: Text {
    /// The IR node of `expr` cast to this type.
    fn cast_node(expr: ExprNode) -> ExprNode;
}

/// Binds any serializable value as a JSON parameter.
pub fn json<T: serde::Serialize>(value: &T) -> Expr<serde_json::Value> {
    Expr::from_node(ExprNode::Param(crate::value::Value::Json(
        serde_json::to_value(value).expect("JSON parameter failed to serialize"),
    )))
}

/// Binds a value as a parameter expression.
pub fn bind<T: ScalarColumn>(v: T) -> Expr<T> {
    Expr::from_node(ExprNode::Param(v.to_value()))
}

type Base<T> = <T as ScalarColumn>::Base;

fn binary(op: BinOp, lhs: ExprNode, rhs: ExprNode) -> Expr<bool> {
    Expr::from_node(ExprNode::Binary(op, Box::new(lhs), Box::new(rhs)))
}

/// Operations on scalar expressions and scalar column handles.
///
/// `is_null` and `is_not_null` take any scalar; comparisons and orderings
/// need a [`Comparable`] base type, which [`Json<T>`](crate::Json) is not.
#[allow(
    clippy::wrong_self_convention,
    reason = "builder methods consume their operand, like every other operator here"
)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be compared or ordered directly",
    note = "only scalar columns and expressions support comparisons; reach into a JSON column with a path (`prefs.theme` / `.path(\"theme\")`)"
)]
pub trait ExprOps: Sized {
    /// The value type; comparisons accept its base type (`T` for `Option<T>`).
    type Ty: ScalarColumn;

    /// The IR node of this operand.
    fn into_expr_node(self) -> ExprNode;

    /// `self = rhs`.
    fn eq(self, rhs: impl IntoOperand<Base<Self::Ty>>) -> Expr<bool>
    where
        Base<Self::Ty>: Comparable,
    {
        binary(BinOp::Eq, self.into_expr_node(), rhs.into_operand())
    }
    /// `self <> rhs`.
    fn ne(self, rhs: impl IntoOperand<Base<Self::Ty>>) -> Expr<bool>
    where
        Base<Self::Ty>: Comparable,
    {
        binary(BinOp::Ne, self.into_expr_node(), rhs.into_operand())
    }
    /// `self < rhs`.
    fn lt(self, rhs: impl IntoOperand<Base<Self::Ty>>) -> Expr<bool>
    where
        Base<Self::Ty>: Comparable,
    {
        binary(BinOp::Lt, self.into_expr_node(), rhs.into_operand())
    }
    /// `self <= rhs`.
    fn le(self, rhs: impl IntoOperand<Base<Self::Ty>>) -> Expr<bool>
    where
        Base<Self::Ty>: Comparable,
    {
        binary(BinOp::Le, self.into_expr_node(), rhs.into_operand())
    }
    /// `self > rhs`.
    fn gt(self, rhs: impl IntoOperand<Base<Self::Ty>>) -> Expr<bool>
    where
        Base<Self::Ty>: Comparable,
    {
        binary(BinOp::Gt, self.into_expr_node(), rhs.into_operand())
    }
    /// `self >= rhs`.
    fn ge(self, rhs: impl IntoOperand<Base<Self::Ty>>) -> Expr<bool>
    where
        Base<Self::Ty>: Comparable,
    {
        binary(BinOp::Ge, self.into_expr_node(), rhs.into_operand())
    }

    /// `self LIKE pattern` (case-sensitive, `\` escapes, on every dialect).
    fn like(self, pattern: impl IntoExpr<String>) -> Expr<bool>
    where
        Self::Ty: ScalarColumn<Base = String>,
        Base<Self::Ty>: Comparable,
    {
        binary(BinOp::Like, self.into_expr_node(), pattern.into_node())
    }

    /// `self IN (items..)`. An empty list matches nothing.
    fn in_<I>(self, items: I) -> Expr<bool>
    where
        I: IntoIterator,
        I::Item: IntoOperand<Base<Self::Ty>>,
        Base<Self::Ty>: Comparable,
    {
        in_list(self.into_expr_node(), items, false)
    }

    /// `self NOT IN (items..)`. An empty list matches everything.
    fn not_in<I>(self, items: I) -> Expr<bool>
    where
        I: IntoIterator,
        I::Item: IntoOperand<Base<Self::Ty>>,
        Base<Self::Ty>: Comparable,
    {
        in_list(self.into_expr_node(), items, true)
    }

    /// `self` cast to bounded text: `.cast::<VarChar<N>>()`.
    ///
    /// Text longer than `N` characters keeps its first `N` on every
    /// dialect, as PostgreSQL's explicit cast does: `CAST(.. AS varchar(N))`
    /// on PostgreSQL, `CAST(LEFT(.., N) AS CHAR(N) CHARACTER SET utf8mb4)` on
    /// MySQL (cut first, so MySQL never warns on a read or rejects a write
    /// to a functional index), `substr(.., 1, N)` on SQLite (whose own cast
    /// ignores the length). So a unique index over a cast enforces
    /// uniqueness of the first `N` characters: two values sharing them
    /// collide even when they differ later.
    fn cast<C: CastTarget>(self) -> Expr<C>
    where
        Base<Self::Ty>: Text,
    {
        Expr::from_node(C::cast_node(self.into_expr_node()))
    }

    /// `self IS NULL`.
    fn is_null(self) -> Expr<bool> {
        Expr::from_node(ExprNode::Unary(
            UnOp::IsNull,
            Box::new(self.into_expr_node()),
        ))
    }
    /// `self IS NOT NULL`.
    fn is_not_null(self) -> Expr<bool> {
        Expr::from_node(ExprNode::Unary(
            UnOp::IsNotNull,
            Box::new(self.into_expr_node()),
        ))
    }

    /// Ascending order (`NULL`s last).
    fn asc(self) -> OrderBy
    where
        Base<Self::Ty>: Comparable,
    {
        OrderBy {
            expr: self.into_expr_node(),
            direction: crate::ir::Direction::Asc,
        }
    }
    /// Descending order (`NULL`s first).
    fn desc(self) -> OrderBy
    where
        Base<Self::Ty>: Comparable,
    {
        OrderBy {
            expr: self.into_expr_node(),
            direction: crate::ir::Direction::Desc,
        }
    }
}

fn in_list<B, I>(expr: ExprNode, items: I, negated: bool) -> Expr<bool>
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

impl<T: ScalarColumn> ExprOps for Expr<T> {
    type Ty = T;
    fn into_expr_node(self) -> ExprNode {
        self.node
    }
}

impl<E, T: ScalarColumn> ExprOps for Column<E, T, Scalar> {
    type Ty = T;
    fn into_expr_node(self) -> ExprNode {
        ExprNode::Column(self.column_ref())
    }
}

impl<T: ScalarColumn<Base = bool>> Expr<T> {
    /// `self AND rhs`.
    pub fn and(self, rhs: impl IntoExpr<bool>) -> Expr<bool> {
        binary(BinOp::And, self.node, rhs.into_node())
    }
    /// `self OR rhs`.
    pub fn or(self, rhs: impl IntoExpr<bool>) -> Expr<bool> {
        binary(BinOp::Or, self.node, rhs.into_node())
    }
}

impl<T: ScalarColumn<Base = bool>> Not for Expr<T> {
    type Output = Expr<bool>;
    fn not(self) -> Expr<bool> {
        Expr::from_node(ExprNode::Unary(UnOp::Not, Box::new(self.node)))
    }
}

// ---------------------------------------------------------------------------
// JSON columns
// ---------------------------------------------------------------------------

impl<E, T, K> Column<E, T, K> {
    /// Starts a JSON path at key `key`. Only available on JSON columns.
    pub fn path(self, key: &'static str) -> JsonPath
    where
        K: IsJson,
    {
        JsonPath {
            column: self.column_ref(),
            path: vec![PathSeg::Key(key)],
        }
    }
}

// A separate impl so these don't shadow `ExprOps` on scalar columns.
impl<E, T> Column<E, T, JsonKind> {
    /// SQL `NULL` test (not JSON `null`).
    pub fn is_null(self) -> Expr<bool> {
        Expr::from_node(ExprNode::Unary(
            UnOp::IsNull,
            Box::new(ExprNode::Column(self.column_ref())),
        ))
    }

    /// SQL `NOT NULL` test (JSON `null` is not SQL `NULL`).
    pub fn is_not_null(self) -> Expr<bool> {
        Expr::from_node(ExprNode::Unary(
            UnOp::IsNotNull,
            Box::new(ExprNode::Column(self.column_ref())),
        ))
    }
}

/// A path into a JSON column. Missing keys yield SQL `NULL`, so every
/// projection out of a path is nullable.
#[derive(Debug, Clone, PartialEq)]
pub struct JsonPath {
    column: ColumnRef,
    path: Vec<PathSeg>,
}

impl JsonPath {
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
    pub fn text(self) -> Expr<Option<String>> {
        Expr::from_node(self.node(true))
    }

    /// The value at this path as JSON.
    pub fn json(self) -> Expr<Option<serde_json::Value>> {
        Expr::from_node(self.node(false))
    }

    /// The value at this path, cast to a scalar SQL type.
    pub fn cast<T: ScalarColumn>(self) -> Expr<Option<T::Base>> {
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
    pub fn compare<B: ScalarColumn>(self, op: BinOp, value: impl IntoExpr<B>) -> Expr<bool> {
        binary(op, self.scalar_node::<B>(), value.into_node())
    }

    /// `path IN (..)`, reading the path as the items' type.
    pub fn is_in<B: ScalarColumn, I>(self, items: I) -> Expr<bool>
    where
        I: IntoIterator,
        I::Item: IntoExpr<B>,
    {
        in_list(self.scalar_node::<B>(), items, false)
    }

    /// `path ->> .. LIKE pattern`.
    pub fn like(self, pattern: impl IntoExpr<String>) -> Expr<bool> {
        binary(BinOp::Like, self.node(true), pattern.into_node())
    }

    /// Whether the path is missing or JSON `null` (SQL `NULL` under `->>`).
    pub fn is_null(self) -> Expr<bool> {
        Expr::from_node(ExprNode::Unary(UnOp::IsNull, Box::new(self.node(true))))
    }
}

/// Things usable as a boolean condition: boolean expressions and boolean
/// scalar columns (`filter = active`).
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a boolean condition",
    note = "conditions are comparisons, `&&`/`||`/`!` of conditions, or boolean columns"
)]
pub trait IntoCondition {
    /// The condition as a boolean expression.
    fn into_condition(self) -> Expr<bool>;
}

impl<T: ScalarColumn<Base = bool>> IntoCondition for Expr<T> {
    fn into_condition(self) -> Expr<bool> {
        Expr::from_node(self.node)
    }
}

impl<E, T: ScalarColumn<Base = bool>> IntoCondition for Column<E, T, Scalar> {
    fn into_condition(self) -> Expr<bool> {
        Expr::from_node(ExprNode::Column(self.column_ref()))
    }
}
