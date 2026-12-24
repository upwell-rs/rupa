//! [`ExprOps`], the operations on scalar expressions and column handles.

use super::{Expr, InList, IntoExpr, IntoOperand};
use crate::aggregate::Countable;
use crate::column::{Column, Scalar};
use crate::ir::{BinOp, Direction, ExprNode, UnOp};
use crate::order::Order;
use crate::scope::{Merge, Merged, Unscoped};
use crate::value::{Comparable, Ordered, ScalarColumn, Text};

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

pub(crate) type Base<T> = <T as ScalarColumn>::Base;

/// The IR node of `x` as a comparison takes it: marked with its type when
/// that is a type of one's own, whose operators the comparison then uses.
pub(super) fn operand<X: ExprOps>(x: X) -> ExprNode {
    ExprNode::of_type(x.into_expr_node(), Base::<X::Ty>::SQL_TYPE)
}

pub(super) fn binary<S>(op: BinOp, lhs: ExprNode, rhs: ExprNode) -> Expr<bool, S> {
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

impl<T: ScalarColumn, S> ExprOps for Expr<T, S> {
    type Ty = T;
    type Scope = S;
}

impl<E, T: ScalarColumn> ExprOps for Column<E, T, Scalar> {
    type Ty = T;
    type Scope = E;
}
