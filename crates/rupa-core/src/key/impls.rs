//! The built-in [`IdArg`] implementations.
//!
//! Coherence: the blanket `T: IdArg<T>` covers every [`ScalarColumn`]. The
//! other impls are for `str`, `[u8]`, references to them, `Cow`s of keys,
//! owned `String` and `Vec<u8>` keys of bounded ids, and tuples. None of
//! those can be a `ScalarColumn`: `str` and `[u8]` are unsized, and no
//! crate but this one may implement `ScalarColumn` for `&str`, `&[u8]`, a
//! `Cow` or a tuple, which it does not.

use std::borrow::Cow;

use super::{IdArg, KeyError, KeyWriter};
use crate::binary::VarBinary;
use crate::value::ScalarColumn;
use crate::varchar::VarChar;

/// The id itself.
impl<T: ScalarColumn> IdArg<T> for T {
    fn write_key<'k>(&'k self, key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
        key.scalar(self);

        Ok(())
    }
}

/// A borrowed id, as a part of a composite key: `&(&a, &b)`.
impl<T: ScalarColumn> IdArg<T> for &T {
    fn write_key<'k>(&'k self, key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
        key.scalar(*self);

        Ok(())
    }
}

/// Text for a `String` id: `get::<E>("main")`.
impl IdArg<String> for str {
    fn write_key<'k>(&'k self, key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
        key.text(self);

        Ok(())
    }
}

/// Text for a `VarChar<N>` id, checked against `N` before it is copied.
impl<const N: usize> IdArg<VarChar<N>> for str {
    fn write_key<'k>(&'k self, key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
        VarChar::<N>::check(self)?;
        key.text(self);

        Ok(())
    }
}

/// Owned text for a `VarChar<N>` id, checked against `N`.
impl<const N: usize> IdArg<VarChar<N>> for String {
    fn write_key<'k>(&'k self, key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
        <str as IdArg<VarChar<N>>>::write_key(self, key)
    }
}

/// Bytes for a `Vec<u8>` id: `get::<E>(digest.as_slice())`.
impl IdArg<Vec<u8>> for [u8] {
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

/// Owned bytes for a `VarBinary<N>` id, checked against `N`.
impl<const N: usize> IdArg<VarBinary<N>> for Vec<u8> {
    fn write_key<'k>(&'k self, key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
        <[u8] as IdArg<VarBinary<N>>>::write_key(self, key)
    }
}

/// Owned bytes for a `[u8; N]` id, which must be exactly `N` long.
impl<const N: usize> IdArg<[u8; N]> for Vec<u8> {
    fn write_key<'k>(&'k self, key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
        <[u8] as IdArg<[u8; N]>>::write_key(self, key)
    }
}

/// Borrowed text as a part of a composite key: `&("main", "a.b")`.
impl<Id> IdArg<Id> for &str
where
    str: IdArg<Id>,
{
    fn write_key<'k>(&'k self, key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
        <str as IdArg<Id>>::write_key(self, key)
    }
}

/// Borrowed bytes as a part of a composite key.
impl<Id> IdArg<Id> for &[u8]
where
    [u8]: IdArg<Id>,
{
    fn write_key<'k>(&'k self, key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
        <[u8] as IdArg<Id>>::write_key(self, key)
    }
}

/// A key borrowed or owned: `Cow<str>` for a `String` id, a write shape's
/// `Cow` `#[id]` field.
impl<Id, B> IdArg<Id> for Cow<'_, B>
where
    B: ToOwned + IdArg<Id> + ?Sized,
{
    fn write_key<'k>(&'k self, key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
        B::write_key(self, key)
    }
}

/// A composite key: one key per part of the id tuple, in field order.
macro_rules! tuple_keys {
    ($(($($id:ident $arg:ident $index:tt),+)),+ $(,)?) => {$(
        impl<$($id, $arg: IdArg<$id>),+> IdArg<($($id,)+)> for ($($arg,)+) {
            fn write_key<'k>(&'k self, key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
                $(self.$index.write_key(key)?;)+

                Ok(())
            }
        }
    )+};
}

tuple_keys!(
    (A KA 0, B KB 1),
    (A KA 0, B KB 1, C KC 2),
    (A KA 0, B KB 1, C KC 2, D KD 3),
);
