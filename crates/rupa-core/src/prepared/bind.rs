//! [`Bind`]: a call's argument as the value bound to its slot.

use crate::value::{ScalarColumn, SqlType, ValueRef};

/// A value bound to a slot for one call: a repository method's argument,
/// borrowed. Implemented for every type a statement takes as a value
/// ([`IntoExpr`](crate::IntoExpr) or [`IntoOperand`](crate::expr::IntoOperand)
/// for a value of its own type): scalar column types, `str`, `[u8]` and JSON
/// documents; a reference binds what it points to.
#[diagnostic::on_unimplemented(
    message = "`{Self}` can't be bound to a statement's parameter",
    note = "a parameter binds a column type such as `i64` or `String`, `&str`, `&[u8]` or a JSON document"
)]
pub trait Bind {
    /// The value to bind.
    fn bind(&self) -> ValueRef<'_>;
}

impl<T: ScalarColumn> Bind for T {
    fn bind(&self) -> ValueRef<'_> {
        self.to_value_ref()
    }
}

impl Bind for str {
    fn bind(&self) -> ValueRef<'_> {
        ValueRef::Text(self)
    }
}

impl Bind for [u8] {
    fn bind(&self) -> ValueRef<'_> {
        ValueRef::Bytes(self)
    }
}

impl Bind for serde_json::Value {
    fn bind(&self) -> ValueRef<'_> {
        ValueRef::Json(self)
    }
}

/// `None` is SQL `NULL`.
impl Bind for Option<serde_json::Value> {
    fn bind(&self) -> ValueRef<'_> {
        self.as_ref()
            .map_or(ValueRef::Null(SqlType::Json), ValueRef::Json)
    }
}
