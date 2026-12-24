//! Typed expressions over the untyped IR.
//!
//! `Expr<T, S>` is an [`ExprNode`] tagged with the Rust type it evaluates to
//! and the table it reads, its [scope](crate::scope). Comparisons take
//! `impl IntoExpr<Base>` where `Base` is the column type with nullability
//! stripped (`i64` for both `i64` and `Option<i64>`). That way a parameter's
//! type is checked against its column by the compiler, and the operands'
//! scopes are [merged](Merge), so one expression can't mix two tables.

pub mod collection;
mod json;

use std::fmt;
use std::marker::PhantomData;
use std::ops::Not;

use crate::aggregate::Countable;
use crate::column::{Column, IsJson, JsonKind, Scalar};
use crate::filter::{always, is_always};
use crate::ir::{BinOp, ColumnRef, Direction, DslCall, DslFnDef, ExprNode, PathSeg, UnOp};
use crate::order::Order;
use crate::query::Query;
use crate::scope::{Free, Merge, Merged, Unscoped};
use crate::subquery::in_query;
use crate::value::{Comparable, Ordered, ScalarColumn, SqlType, Text};

/// A typed expression: an IR node that evaluates to `T`, over the columns of
/// scope `S` (see [`scope`](crate::scope)). Built from columns, bound values
/// and operators; it never contains SQL text.
///
/// `S` defaults to [`Unscoped`], which every statement accepts. An
/// expression built from columns names its table instead:
/// `User::ACTIVE.eq(true)` is an `Expr<bool, User>`.
#[must_use = "an expression does nothing until a statement uses it"]
pub struct Expr<T, S = Unscoped> {
    node: ExprNode,
    _t: PhantomData<fn() -> (T, S)>,
}

impl<T, S> Clone for Expr<T, S> {
    fn clone(&self) -> Self {
        Self::from_node(self.node.clone())
    }
}

impl<T, S> fmt::Debug for Expr<T, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.node.fmt(f)
    }
}

impl<T, S> Expr<T, S> {
    /// Wraps an untyped node. The caller asserts it evaluates to `T` and
    /// reads only columns of scope `S`; intended for DSL function authors
    /// and generated code.
    pub const fn from_node(node: ExprNode) -> Self {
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

    /// The same expression, its scope no longer tracked: every statement
    /// accepts it, and the columns it names are checked against the
    /// statement's tables before it runs. The explicit way to use a dynamic
    /// column ([`Column::dynamic`](crate::Column::dynamic)) where a scoped
    /// expression is expected.
    pub fn unscoped(self) -> Expr<T, Unscoped> {
        Expr::from_node(self.node)
    }

    /// Infix operator. `op` is static source text; operands are expressions
    /// (and therefore bound parameters when they carry data). The result
    /// reads what its operands read: their scopes [merged](Merge).
    pub fn raw_op<A, B, L, R>(op: &'static str, lhs: Expr<A, L>, rhs: Expr<B, R>) -> Self
    where
        L: Merge<R, Out = S>,
    {
        Self::from_node(ExprNode::RawOp(op, Box::new(lhs.node), Box::new(rhs.node)))
    }

    /// SQL function call by static name. The arguments share the result's
    /// scope; call [`unscoped`](Self::unscoped) on them to mix scopes.
    pub fn call<A, const N: usize>(name: &'static str, args: [Expr<A, S>; N]) -> Self {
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

impl<T: ScalarColumn, S> Expr<T, S> {
    /// A constant of the statement, bound as a parameter: what a DSL
    /// lowering writes for a value of its own, such as a JSON path prefix.
    /// Unlike a value bound from a call, a lowering may read it, and it is
    /// part of the statement rendered once per dialect. It reads no column,
    /// so it fits every scope.
    ///
    /// ```
    /// use rupa_core::Expr;
    /// use rupa_core::ir::ExprNode;
    ///
    /// let prefix = Expr::<String>::constant("$.".to_owned());
    ///
    /// assert!(matches!(prefix.node(), ExprNode::Const(_)));
    /// ```
    pub fn constant(value: T) -> Self {
        Self::from_node(ExprNode::Const(value.into_value()))
    }
}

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
        self.node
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

// JSON expressions are typed `serde_json::Value`: JSON columns, JSON paths
// (`->`), and JSON values bound as parameters. DSL functions over JSON
// (containment, key tests) take `impl IntoExpr<serde_json::Value>`.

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
        self.node
    }
}

impl<S> IntoExpr<serde_json::Value> for Expr<Option<serde_json::Value>, S> {
    type Scope = S;

    fn into_node(self) -> ExprNode {
        self.node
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
pub fn json<T: serde::Serialize>(value: &T) -> Expr<serde_json::Value, Free> {
    Expr::from_node(ExprNode::Value(crate::value::Value::Json(
        serde_json::to_value(value).expect("JSON parameter failed to serialize"),
    )))
}

/// Binds a value as a parameter expression.
pub fn bind<T: ScalarColumn>(v: T) -> Expr<T, Free> {
    Expr::from_node(ExprNode::Value(v.into_value()))
}

type Base<T> = <T as ScalarColumn>::Base;

/// The IR node of `x` as a comparison takes it: marked with its type when
/// that is a type of one's own, whose operators the comparison then uses.
fn operand<X: ExprOps>(x: X) -> ExprNode {
    ExprNode::of_type(x.into_expr_node(), Base::<X::Ty>::SQL_TYPE)
}

fn binary<S>(op: BinOp, lhs: ExprNode, rhs: ExprNode) -> Expr<bool, S> {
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
pub trait ExprOps: Countable<Counted = <Self as ExprOps>::Scope> {
    /// The value type; comparisons accept its base type (`T` for `Option<T>`).
    type Ty: ScalarColumn;

    /// The table the operand reads.
    type Scope;

    /// The IR node of this operand, which is the one counting it reads.
    fn into_expr_node(self) -> ExprNode {
        self.into_counted()
    }

    /// `self = rhs`.
    fn eq<R: IntoOperand<Base<Self::Ty>>>(self, rhs: R) -> Expr<bool, Merged<Self::Scope, R::Scope>>
    where
        Base<Self::Ty>: Comparable,
        Self::Scope: Merge<R::Scope>,
    {
        binary(BinOp::Eq, operand(self), rhs.into_operand())
    }
    /// `self <> rhs`.
    fn ne<R: IntoOperand<Base<Self::Ty>>>(self, rhs: R) -> Expr<bool, Merged<Self::Scope, R::Scope>>
    where
        Base<Self::Ty>: Comparable,
        Self::Scope: Merge<R::Scope>,
    {
        binary(BinOp::Ne, operand(self), rhs.into_operand())
    }
    /// `self < rhs`.
    fn lt<R: IntoOperand<Base<Self::Ty>>>(self, rhs: R) -> Expr<bool, Merged<Self::Scope, R::Scope>>
    where
        Base<Self::Ty>: Ordered,
        Self::Scope: Merge<R::Scope>,
    {
        binary(BinOp::Lt, operand(self), rhs.into_operand())
    }
    /// `self <= rhs`.
    fn le<R: IntoOperand<Base<Self::Ty>>>(self, rhs: R) -> Expr<bool, Merged<Self::Scope, R::Scope>>
    where
        Base<Self::Ty>: Ordered,
        Self::Scope: Merge<R::Scope>,
    {
        binary(BinOp::Le, operand(self), rhs.into_operand())
    }
    /// `self > rhs`.
    fn gt<R: IntoOperand<Base<Self::Ty>>>(self, rhs: R) -> Expr<bool, Merged<Self::Scope, R::Scope>>
    where
        Base<Self::Ty>: Ordered,
        Self::Scope: Merge<R::Scope>,
    {
        binary(BinOp::Gt, operand(self), rhs.into_operand())
    }
    /// `self >= rhs`.
    fn ge<R: IntoOperand<Base<Self::Ty>>>(self, rhs: R) -> Expr<bool, Merged<Self::Scope, R::Scope>>
    where
        Base<Self::Ty>: Ordered,
        Self::Scope: Merge<R::Scope>,
    {
        binary(BinOp::Ge, operand(self), rhs.into_operand())
    }

    /// `self LIKE pattern` (case-sensitive, `\` escapes, on every dialect).
    fn like<P: IntoExpr<String>>(self, pattern: P) -> Expr<bool, Merged<Self::Scope, P::Scope>>
    where
        Self::Ty: ScalarColumn<Base = String>,
        Base<Self::Ty>: Comparable,
        Self::Scope: Merge<P::Scope>,
    {
        binary(BinOp::Like, self.into_expr_node(), pattern.into_node())
    }

    /// `self IN (items..)`, or `self IN (query)`. An empty list matches
    /// nothing. A query ([`ColumnQuery`](crate::subquery::ColumnQuery))
    /// yields one column of the operand's type:
    /// `Book::AUTHOR_ID.in_(select::<Author>().column(Author::ID))`.
    fn in_<L>(self, items: L) -> Expr<bool, Merged<Self::Scope, L::Scope>>
    where
        L: InList<Base<Self::Ty>>,
        Base<Self::Ty>: Comparable,
        Self::Scope: Merge<L::Scope>,
    {
        Expr::from_node(items.into_in(operand(self), false))
    }

    /// `self NOT IN (items..)`, or `self NOT IN (query)`. An empty list
    /// matches everything. SQL's `NULL` semantics hold on every dialect: a
    /// `NULL` item (or row) and no match make the test `NULL`, which no
    /// filter keeps.
    fn not_in<L>(self, items: L) -> Expr<bool, Merged<Self::Scope, L::Scope>>
    where
        L: InList<Base<Self::Ty>>,
        Base<Self::Ty>: Comparable,
        Self::Scope: Merge<L::Scope>,
    {
        Expr::from_node(items.into_in(operand(self), true))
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
    fn cast<C: CastTarget>(self) -> Expr<C, Self::Scope>
    where
        Base<Self::Ty>: Text,
    {
        Expr::from_node(C::cast_node(self.into_expr_node()))
    }

    /// `self IS NULL`. A composite is `NULL` itself, not when all its
    /// fields are.
    fn is_null(self) -> Expr<bool, Self::Scope> {
        Expr::from_node(ExprNode::Unary(UnOp::IsNull, Box::new(operand(self))))
    }
    /// `self IS NOT NULL`. A composite with `NULL` fields is not `NULL`.
    fn is_not_null(self) -> Expr<bool, Self::Scope> {
        Expr::from_node(ExprNode::Unary(UnOp::IsNotNull, Box::new(operand(self))))
    }

    /// Ascending order (`NULL`s last), over this operand's scope.
    fn asc(self) -> Order<Self::Scope>
    where
        Base<Self::Ty>: Comparable,
    {
        Order::new(self.into_expr_node(), Direction::Asc)
    }
    /// Descending order (`NULL`s first), over this operand's scope.
    fn desc(self) -> Order<Self::Scope>
    where
        Base<Self::Ty>: Comparable,
    {
        Order::new(self.into_expr_node(), Direction::Desc)
    }

    /// This operand as an expression whose scope is not tracked: see
    /// [`Expr::unscoped`].
    fn unscoped(self) -> Expr<Self::Ty, Unscoped> {
        Expr::from_node(self.into_expr_node())
    }
}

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
        in_list::<B, I, ()>(expr, self, negated).node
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

fn in_list<B, I, S>(expr: ExprNode, items: I, negated: bool) -> Expr<bool, S>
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

impl<T: ScalarColumn, S> ExprOps for Expr<T, S> {
    type Ty = T;
    type Scope = S;
}

impl<E, T: ScalarColumn> ExprOps for Column<E, T, Scalar> {
    type Ty = T;
    type Scope = E;
}

impl<T: ScalarColumn<Base = bool>, S> Expr<T, S> {
    /// `self AND rhs`. An empty [filter](crate::filter)'s `TRUE` on either
    /// side leaves the other.
    pub fn and<R: IntoExpr<bool>>(self, rhs: R) -> Expr<bool, Merged<S, R::Scope>>
    where
        S: Merge<R::Scope>,
    {
        let rhs = rhs.into_node();

        match (is_always(&self.node), is_always(&rhs)) {
            (true, _) => Expr::from_node(rhs),
            (_, true) => Expr::from_node(self.node),
            _ => binary(BinOp::And, self.node, rhs),
        }
    }
    /// `self OR rhs`. An empty [filter](crate::filter)'s `TRUE` on either
    /// side makes the whole condition `TRUE`.
    pub fn or<R: IntoExpr<bool>>(self, rhs: R) -> Expr<bool, Merged<S, R::Scope>>
    where
        S: Merge<R::Scope>,
    {
        let rhs = rhs.into_node();

        if is_always(&self.node) || is_always(&rhs) {
            return Expr::from_node(always());
        }

        binary(BinOp::Or, self.node, rhs)
    }
}

impl<T: ScalarColumn<Base = bool>, S> Not for Expr<T, S> {
    type Output = Expr<bool, S>;
    fn not(self) -> Expr<bool, S> {
        Expr::from_node(ExprNode::Unary(UnOp::Not, Box::new(self.node)))
    }
}

// ---------------------------------------------------------------------------
// JSON columns
// ---------------------------------------------------------------------------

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
        Expr::from_node(self.node)
    }
}

impl<E, T: ScalarColumn<Base = bool>> IntoCondition for Column<E, T, Scalar> {
    type Scope = E;

    fn into_condition(self) -> Expr<bool, E> {
        Expr::from_node(ExprNode::Column(self.column_ref()))
    }
}
