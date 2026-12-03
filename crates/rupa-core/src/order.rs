//! Sort keys typed by the table they read.
//!
//! [`ExprOps::asc`](crate::ExprOps::asc) and
//! [`desc`](crate::ExprOps::desc) build an [`Order<S>`]: an IR sort key
//! that keeps its operand's [scope](crate::scope). A select on `E` takes
//! sort keys [`Within<E>`](crate::Within), a join those
//! [`WithinJoin`](crate::WithinJoin) of its first source, so ordering by
//! another table's column fails to compile, as filtering by one does.

use std::fmt;
use std::marker::PhantomData;

use crate::ir::{Direction, ExprNode, OrderBy};
use crate::scope::Unscoped;

/// A sort key over columns of scope `S`. Built by
/// [`ExprOps::asc`](crate::ExprOps::asc) and
/// [`desc`](crate::ExprOps::desc); [`Order::from_ir`] wraps an untyped
/// [`OrderBy`].
pub struct Order<S = Unscoped> {
    order: OrderBy,
    _s: PhantomData<fn() -> S>,
}

impl<S> Order<S> {
    pub(crate) fn new(expr: ExprNode, direction: Direction) -> Self {
        Self::wrap(OrderBy { expr, direction })
    }

    fn wrap(order: OrderBy) -> Self {
        Self {
            order,
            _s: PhantomData,
        }
    }

    /// The untyped IR sort key.
    pub fn ir(&self) -> &OrderBy {
        &self.order
    }

    /// The untyped IR sort key, by value.
    pub fn into_ir(self) -> OrderBy {
        self.order
    }

    /// The same sort key, its scope no longer tracked: every statement
    /// accepts it, and the columns it names are checked against the
    /// statement's tables before it runs. See
    /// [`Expr::unscoped`](crate::Expr::unscoped).
    pub fn unscoped(self) -> Order<Unscoped> {
        Order::wrap(self.order)
    }
}

impl Order<Unscoped> {
    /// Wraps an untyped IR sort key. Its columns are not tracked at compile
    /// time; the run-time check refuses one of a table the statement
    /// doesn't read.
    pub fn from_ir(order: OrderBy) -> Self {
        Self::wrap(order)
    }
}

impl<S> Clone for Order<S> {
    fn clone(&self) -> Self {
        Self::wrap(self.order.clone())
    }
}

impl<S> fmt::Debug for Order<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.order.fmt(f)
    }
}

impl<S> PartialEq for Order<S> {
    fn eq(&self, other: &Self) -> bool {
        self.order == other.order
    }
}
