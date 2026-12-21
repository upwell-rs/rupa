//! The forms a byte value comes in: `Vec<u8>`, [`Bytes`], `&[u8]`, a
//! reference to one of them and, in a write shape, `Cow<[u8]>`. Whichever
//! type a byte column's field has, every form of it is accepted.
//!
//! A type already stands for itself through the blanket impls (`T` is an
//! `IntoExpr<T>`, an `IdArg<T>`, ..). The impls here are for the other forms.
//!
//! | given to | trait | copies |
//! |---|---|---|
//! | a comparison, `set_expr` | [`IntoExpr`], [`IntoOperand`] | borrowed bytes, not a `&Bytes` |
//! | `set` | [`SetValue`] | as above |
//! | an id | [`IdArg`] | nothing |
//! | a write shape's field | [`FieldIs`] | nothing |
//! | a shape converted from its entity | [`Lend`], [`Take`] | nothing |

use std::borrow::Cow;

use bytes::Bytes;

use crate::binary::VarBinary;
use crate::column::__private::{FieldIs, Lend, Take};
use crate::column::{Column, Scalar, SetValue};
use crate::expr::{IntoExpr, IntoOperand};
use crate::ir::ExprNode;
use crate::key::{IdArg, KeyError, KeyWriter};
use crate::prepared::Placeholder;
use crate::scope::Free;
use crate::value::{SqlType, Value, ValueRef};

/// Implements `$operand` over a byte column for each form, and how it
/// becomes the [`Bytes`] the statement owns.
macro_rules! operands {
    (@one [$($generics:tt)*] $operand:ident::$method:ident, $column:ty, $form:ty, $convert:path) => {
        impl<$($generics)*> $operand<$column> for $form {
            type Scope = Free;

            fn $method(self) -> ExprNode {
                ExprNode::Value(Value::Bytes($convert(self)))
            }
        }
    };
    ($($operand:ident::$method:ident for $generics:tt $column:ty {
        $($form:ty => $convert:path),+ $(,)?
    })+) => {$($(
        operands!(@one $generics $operand::$method, $column, $form, $convert);
    )+)+};
}

operands! {
    IntoExpr::into_node for [] Vec<u8> {
        Bytes => Bytes::from,
        &Bytes => Bytes::clone,
        &[u8] => Bytes::copy_from_slice,
        &&[u8] => Bytes::copy_from_slice,
    }
    IntoExpr::into_node for [] Bytes {
        Vec<u8> => Bytes::from,
        &Vec<u8> => Bytes::copy_from_slice,
        &[u8] => Bytes::copy_from_slice,
        &&[u8] => Bytes::copy_from_slice,
    }
    IntoOperand::into_operand for [const N: usize] VarBinary<N> {
        Vec<u8> => Bytes::from,
        &Vec<u8> => Bytes::copy_from_slice,
        Bytes => Bytes::from,
        &Bytes => Bytes::clone,
        &[u8] => Bytes::copy_from_slice,
        &&[u8] => Bytes::copy_from_slice,
    }
    IntoOperand::into_operand for [const N: usize] [u8; N] {
        Vec<u8> => Bytes::from,
        &Vec<u8> => Bytes::copy_from_slice,
        Bytes => Bytes::from,
        &Bytes => Bytes::clone,
        &[u8] => Bytes::copy_from_slice,
        &&[u8] => Bytes::copy_from_slice,
    }
}

/// A placeholder compares with bounded bytes wherever its argument does.
macro_rules! bounded_placeholders {
    ($($argument:ty),+ $(,)?) => {$(
        impl<const N: usize> IntoOperand<VarBinary<N>> for Placeholder<$argument> {
            type Scope = Free;

            fn into_operand(self) -> ExprNode {
                ExprNode::Param(self.slot())
            }
        }

        impl<const N: usize> IntoOperand<[u8; N]> for Placeholder<$argument> {
            type Scope = Free;

            fn into_operand(self) -> ExprNode {
                ExprNode::Param(self.slot())
            }
        }
    )+};
}

bounded_placeholders!(Vec<u8>, &Vec<u8>, Bytes, &Bytes, &[u8], &&[u8]);

/// Bytes for a `Vec<u8>` id: `get::<E>(digest.as_slice())`.
impl IdArg<Vec<u8>> for [u8] {
    fn write_key<'k>(&'k self, key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
        key.bytes(self);

        Ok(())
    }
}

/// Bytes for a [`Bytes`] id.
impl IdArg<Bytes> for [u8] {
    fn write_key<'k>(&'k self, key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
        key.bytes(self);

        Ok(())
    }
}

/// Bytes for a `VarBinary<N>` id, checked against `N` before they are copied.
impl<const N: usize> IdArg<VarBinary<N>> for [u8] {
    fn write_key<'k>(&'k self, key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
        VarBinary::<N>::check(self)?;
        key.bytes(self);

        Ok(())
    }
}

/// Bytes for a `[u8; N]` id, which must be exactly `N` long.
impl<const N: usize> IdArg<[u8; N]> for [u8] {
    fn write_key<'k>(&'k self, key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
        if self.len() != N {
            return Err(KeyError::ByteLength {
                expected: N,
                len: self.len(),
            });
        }

        key.bytes(self);

        Ok(())
    }
}

/// Every other form of a byte id is written, and checked, as its bytes.
macro_rules! keys {
    (@one [$($generics:tt)*] $id:ty, $form:ty) => {
        #[diagnostic::do_not_recommend]
        impl<$($generics)*> IdArg<$id> for $form {
            fn write_key<'k>(&'k self, key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
                <[u8] as IdArg<$id>>::write_key(self, key)
            }
        }
    };
    ($($generics:tt $id:ty => $($form:ty),+;)+) => {$($(
        keys!(@one $generics $id, $form);
    )+)+};
}

keys! {
    [] Vec<u8> => Bytes, &Bytes;
    [] Bytes => Vec<u8>, &Vec<u8>;
    [const N: usize] VarBinary<N> => Vec<u8>, &Vec<u8>, Bytes, &Bytes;
    [const N: usize] [u8; N] => Vec<u8>, &Vec<u8>, Bytes, &Bytes;
}

/// Nullable bytes, borrowed.
fn nullable(value: Option<&[u8]>) -> ValueRef<'_> {
    value.map_or(ValueRef::Null(SqlType::Bytes), ValueRef::Bytes)
}

/// The write shape fields of a column of `$field`, whose other form is
/// `$other`, and what a shape takes from a field of it. The compiler keeps
/// them out of its suggestions for another column's field, where they would
/// push out the forms of that column.
macro_rules! shapes {
    ($($field:ty, $other:ty;)+) => {$(
        #[diagnostic::do_not_recommend]
        impl<E> FieldIs<$other> for Column<E, $field, Scalar> {
            fn write<'v>(&self, value: &'v $other) -> ValueRef<'v> {
                ValueRef::Bytes(value)
            }
        }

        #[diagnostic::do_not_recommend]
        impl<'a, E> FieldIs<&'a $other> for Column<E, $field, Scalar> {
            fn write<'v>(&self, value: &'v &'a $other) -> ValueRef<'v> {
                ValueRef::Bytes(value)
            }
        }

        #[diagnostic::do_not_recommend]
        impl<'a, E> FieldIs<&'a [u8]> for Column<E, $field, Scalar> {
            fn write<'v>(&self, value: &'v &'a [u8]) -> ValueRef<'v> {
                ValueRef::Bytes(value)
            }
        }

        #[diagnostic::do_not_recommend]
        impl<'a, E> FieldIs<Cow<'a, [u8]>> for Column<E, $field, Scalar> {
            fn write<'v>(&self, value: &'v Cow<'a, [u8]>) -> ValueRef<'v> {
                ValueRef::Bytes(value)
            }
        }

        #[diagnostic::do_not_recommend]
        impl<E> FieldIs<Option<$other>> for Column<E, Option<$field>, Scalar> {
            fn write<'v>(&self, value: &'v Option<$other>) -> ValueRef<'v> {
                nullable(value.as_deref())
            }
        }

        #[diagnostic::do_not_recommend]
        impl<'a, E> FieldIs<Option<&'a $other>> for Column<E, Option<$field>, Scalar> {
            fn write<'v>(&self, value: &'v Option<&'a $other>) -> ValueRef<'v> {
                nullable(value.map(|bytes| &bytes[..]))
            }
        }

        #[diagnostic::do_not_recommend]
        impl<'a, E> FieldIs<Option<&'a [u8]>> for Column<E, Option<$field>, Scalar> {
            fn write<'v>(&self, value: &'v Option<&'a [u8]>) -> ValueRef<'v> {
                nullable(*value)
            }
        }

        #[diagnostic::do_not_recommend]
        impl<'a, E> FieldIs<Option<Cow<'a, [u8]>>> for Column<E, Option<$field>, Scalar> {
            fn write<'v>(&self, value: &'v Option<Cow<'a, [u8]>>) -> ValueRef<'v> {
                nullable(value.as_deref())
            }
        }

        impl<'a> Lend<'a, $field> for &'a [u8] {
            fn lend(field: &'a $field) -> Self {
                field
            }
        }

        impl<'a> Lend<'a, $field> for Cow<'a, [u8]> {
            fn lend(field: &'a $field) -> Self {
                Cow::Borrowed(field)
            }
        }

        impl<'a> Lend<'a, Option<$field>> for Option<&'a [u8]> {
            fn lend(field: &'a Option<$field>) -> Self {
                field.as_deref()
            }
        }

        impl<'a> Lend<'a, Option<$field>> for Option<Cow<'a, [u8]>> {
            fn lend(field: &'a Option<$field>) -> Self {
                field.as_deref().map(Cow::Borrowed)
            }
        }

        impl Take<$other> for $field {
            fn take(field: $other) -> Self {
                field.into()
            }
        }

        impl Take<Option<$other>> for Option<$field> {
            fn take(field: Option<$other>) -> Self {
                field.map(Into::into)
            }
        }
    )+};
}

shapes! {
    Vec<u8>, Bytes;
    Bytes, Vec<u8>;
}

/// The values `set` takes for a byte field besides the field's own type. A
/// nullable field takes the plain forms, not an `Option` of another one:
/// `set(column, &None)` could then no longer infer its type.
macro_rules! assignments {
    ($($field:ty { $($form:ty => $convert:path),+ $(,)? })+) => {$($(
        #[diagnostic::do_not_recommend]
        impl SetValue<$field, Scalar> for $form {
            fn encode_for<E>(&self, _column: &Column<E, $field, Scalar>) -> Value {
                Value::Bytes($convert(self))
            }
        }
    )+)+};
}

assignments! {
    Vec<u8> {
        [u8] => Bytes::copy_from_slice,
        &[u8] => Bytes::copy_from_slice,
        Bytes => Bytes::clone,
        &Bytes => Bytes::clone,
        &Vec<u8> => Bytes::copy_from_slice,
    }
    Bytes {
        [u8] => Bytes::copy_from_slice,
        &[u8] => Bytes::copy_from_slice,
        Vec<u8> => Bytes::copy_from_slice,
        &Vec<u8> => Bytes::copy_from_slice,
        &Bytes => Bytes::clone,
    }
    Option<Vec<u8>> {
        [u8] => Bytes::copy_from_slice,
        &[u8] => Bytes::copy_from_slice,
        Vec<u8> => Bytes::copy_from_slice,
        &Vec<u8> => Bytes::copy_from_slice,
        Bytes => Bytes::clone,
        &Bytes => Bytes::clone,
    }
    Option<Bytes> {
        [u8] => Bytes::copy_from_slice,
        &[u8] => Bytes::copy_from_slice,
        Vec<u8> => Bytes::copy_from_slice,
        &Vec<u8> => Bytes::copy_from_slice,
        Bytes => Bytes::clone,
        &Bytes => Bytes::clone,
    }
}

#[cfg(test)]
mod tests;
