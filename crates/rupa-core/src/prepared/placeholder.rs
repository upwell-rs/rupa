//! [`Placeholder`]: where a call's value goes in a statement built once.

use std::fmt;
use std::marker::PhantomData;

use bytes::Bytes;

use crate::binary::VarBinary;
use crate::expr::{IntoExpr, IntoOperand};
use crate::ir::{ExprNode, Slot};
use crate::scope::Free;
use crate::varchar::VarChar;

/// The value of slot `n` of a statement built once, standing where an
/// argument of type `A` would: it fits wherever an expression of `A` fits, so
/// the statement is type-checked as if built with the argument, and becomes
/// an [`ExprNode::Param`] slot the call binds.
///
/// The slot is bound as `A` alone says ([`Bind`](super::Bind)), whatever
/// column it goes to. So a JSON column takes the placeholder of a `Json<T>`,
/// for a `T` field marked `#[column(json)]` too, and none of a plain `T`,
/// such as a `String` that would be bound as text.
pub struct Placeholder<A> {
    slot: Slot,
    argument: PhantomData<fn() -> A>,
}

impl<A> Placeholder<A> {
    /// The placeholder of slot `slot`.
    pub const fn new(slot: u16) -> Self {
        Self {
            slot: Slot(slot),
            argument: PhantomData,
        }
    }

    /// Its slot.
    pub const fn slot(&self) -> Slot {
        self.slot
    }
}

impl<A> Clone for Placeholder<A> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<A> Copy for Placeholder<A> {}

impl<A> fmt::Debug for Placeholder<A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Placeholder")
            .field(&self.slot.0)
            .field(&std::any::type_name::<A>())
            .finish()
    }
}

impl<T, A: IntoExpr<T>> IntoExpr<T> for Placeholder<A> {
    type Scope = A::Scope;

    fn into_node(self) -> ExprNode {
        ExprNode::Param(self.slot)
    }
}

/// Plain text and bytes compare with their bounded columns, as they do as
/// values.
macro_rules! operand {
    ($($column:ty => $($argument:ty),+;)+) => {$($(
        impl<const N: usize> IntoOperand<$column> for Placeholder<$argument> {
            type Scope = Free;

            fn into_operand(self) -> ExprNode {
                ExprNode::Param(self.slot)
            }
        }
    )+)+};
}

operand! {
    VarChar<N> => &str, String;
    VarBinary<N> => Vec<u8>, &Vec<u8>, Bytes, &Bytes, &[u8], &&[u8];
    [u8; N] => Vec<u8>, &Vec<u8>, Bytes, &Bytes, &[u8], &&[u8];
}
