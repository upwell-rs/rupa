//! The built-in [`IdArg`] implementations.
//!
//! Coherence: the blanket `T: IdArg<T>` covers every [`ScalarColumn`]. The
//! other impls are for `str`, `[u8]`, references to them, `Cow`s of keys,
//! owned `String` keys of bounded ids, tuples, and the forms of a byte id
//! (`byte_forms`). None of the first ones can be a `ScalarColumn`: `str` and `[u8]` are unsized, and no
//! crate but this one may implement `ScalarColumn` for `&str`, `&[u8]`, a
//! `Cow` or a tuple, which it does not.

use std::borrow::Cow;

use super::{IdArg, KeyError, KeyWriter};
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
