//! [`SetValue`]: what `set` writes to a column.

use super::{Column, Scalar};
use crate::value::Value;

/// A value [`UpdateBuilder::set`](crate::builder::UpdateBuilder::set) writes
/// to a field of type `T`, stored as kind `K`: a `T`, or for a byte column
/// (`Vec<u8>`, `Bytes` or an `Option` of either) any form of its bytes,
/// `Vec<u8>`, `Bytes`, `[u8]` or a reference to one, or for a text column
/// (`String` or `Option<String>`) plain text, `str`, `&str` and a `&String`.
/// A nullable column takes the plain forms, not an `Option` of another one,
/// so that `set(column, &None)` still infers its type. A `VarChar<N>` column
/// takes only its own type, as building one can fail.
#[diagnostic::on_unimplemented(
    message = "a field of type `{T}` can't be set to a `{Self}`",
    label = "expected a `{T}`",
    note = "`set` takes a reference to the field's type, or plain text for a text field; `set_expr` takes an expression"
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

/// A text value holding a copy of `text`.
fn text(text: &str) -> Value {
    Value::Text(text.to_owned())
}

/// Implements [`SetValue`] for each form of text a text column accepts.
macro_rules! text_forms {
    ($($field:ty { $($form:ty),+ $(,)? })+) => {$($(
        #[diagnostic::do_not_recommend]
        impl SetValue<$field, Scalar> for $form {
            fn encode_for<E>(&self, _column: &Column<E, $field, Scalar>) -> Value {
                text(self)
            }
        }
    )+)+};
}

text_forms! {
    String { str, &str, &String }
    Option<String> { str, &str, String, &String }
}
