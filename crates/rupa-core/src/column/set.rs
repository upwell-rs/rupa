//! [`SetValue`]: what `set` writes to a column.

use super::Column;
use crate::value::Value;

/// A value [`UpdateBuilder::set`](crate::builder::UpdateBuilder::set) writes
/// to a field of type `T`, stored as kind `K`: a `T`, or for a byte column
/// (`Vec<u8>`, `Bytes` or an `Option` of either) any form of its bytes,
/// `Vec<u8>`, `Bytes`, `[u8]` or a reference to one.
#[diagnostic::on_unimplemented(
    message = "a field of type `{T}` can't be set to a `{Self}`",
    label = "expected a `{T}`",
    note = "`set` takes a reference to the field's type; `set_expr` takes an expression, or a `&str` for a `String` field"
)]
pub trait SetValue<T, K> {
    /// The value, encoded as `column` stores it.
    fn encode_for<E>(&self, column: &Column<E, T, K>) -> Value;
}

/// The field's own type.
impl<T, K> SetValue<T, K> for T {
    fn encode_for<E>(&self, column: &Column<E, T, K>) -> Value {
        column.encode(self)
    }
}
