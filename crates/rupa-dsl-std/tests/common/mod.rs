//! Helpers shared by the DSL function tests.

use rupa_core::Expr;
use rupa_core::ir::{ColumnRef, ExprNode};

pub fn col<T>(name: &'static str) -> Expr<T> {
    Expr::from_node(ExprNode::Column(ColumnRef::new(name)))
}
