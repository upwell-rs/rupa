//! [`Expr`], an IR node tagged with its type and scope.

use std::fmt;
use std::marker::PhantomData;
use std::ops::Not;

use super::IntoExpr;
use super::ops::binary;
use crate::filter::{always, is_always};
use crate::ir::{BinOp, DslCall, DslFnDef, ExprNode, UnOp};
use crate::scope::{Merge, Merged, Unscoped};
use crate::value::ScalarColumn;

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
