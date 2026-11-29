//! By-id keys: what [`get`](crate::get), `delete().by_id` and repository
//! by-id methods accept for an entity's id.
//!
//! A lookup takes any `K: IdArg<E::Id>`, so callers pass what they already
//! hold instead of building an owned id:
//!
//! | id type | keys |
//! |---|---|
//! | any scalar `T` | `&T` |
//! | `String` | `&str`, `&String` |
//! | `VarChar<N>` | `&str`, `&String`, `&VarChar<N>`; longer than `N` is [`KeyError::Text`] |
//! | `Vec<u8>` | `&[u8]`, `&Vec<u8>` |
//! | `VarBinary<N>` | `&[u8]`, `&Vec<u8>`, `&VarBinary<N>`; longer than `N` is [`KeyError::Bytes`] |
//! | `[u8; N]` | `&[u8]`, `&Vec<u8>`, `&[u8; N]`; another length is [`KeyError::ByteLength`] |
//! | `(A, B, ..)`, up to 4 | `&(KA, KB, ..)` of keys for each part: `&("main", "a.b")` |
//!
//! A key that cannot identify a row of its id type is refused when the query
//! runs, before anything is sent, with [`ResultError::Key`](crate::ResultError::Key).
//! It is never truncated.
//!
//! # Copies
//!
//! A borrowed key saves the caller's copy (`&str` needs no `String`). The
//! query still owns its parameter values, so [`KeyWriter`] copies the key
//! once into a [`Value`]. Borrowed binding (upwell-rs/rupa#36) removes that
//! copy without changing [`IdArg`]: implementations hand the writer borrows
//! tied to `&'k self`, which it may then keep instead of copying.

mod impls;

use std::marker::PhantomData;

use crate::binary::BytesTooLong;
use crate::value::{ScalarColumn, Value};
use crate::varchar::TooLong;

/// A key that identifies one row by the id `Id`: the id itself, or a
/// borrowed form of it. See the [module docs](self) for the implementations.
///
/// An implementation writes the id column values, in `Relation::ID_COLUMNS`
/// order, through [`KeyWriter`]'s methods, and refuses a value its id type
/// cannot hold with a [`KeyError`].
///
/// ```
/// use rupa_core::key::{IdArg, KeyError, KeyWriter};
///
/// /// A stack name: looks up `String` ids without allocating one.
/// struct StackName<'a>(&'a str);
///
/// impl IdArg<String> for StackName<'_> {
///     fn write_key<'k>(&'k self, key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
///         key.text(self.0);
///
///         Ok(())
///     }
/// }
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a key for an id of type `{Id}`",
    label = "not a key for `{Id}`",
    note = "pass the id (`&{Id}`) or a borrowed form of it: `&str` for `String` and `VarChar<N>` ids, `&[u8]` for byte ids, a tuple of keys for a composite id"
)]
pub trait IdArg<Id> {
    /// Writes the id column values this key stands for into `key`, or says
    /// why the key cannot identify a row of `Id`.
    fn write_key<'k>(&'k self, key: &mut KeyWriter<'k>) -> Result<(), KeyError>;
}

/// Receives the id column values of a key ([`IdArg::write_key`]), in
/// `Relation::ID_COLUMNS` order.
///
/// Each method borrows its value for `'k`, the lifetime of the key. Today
/// the writer copies it into an owned [`Value`]; with borrowed binding
/// (upwell-rs/rupa#36) it can keep the borrow, so implementations stay as
/// they are.
#[derive(Debug)]
pub struct KeyWriter<'k> {
    values: Vec<Value>,
    _key: PhantomData<&'k ()>,
}

impl<'k> KeyWriter<'k> {
    /// A writer for a key of `columns` id columns.
    pub(crate) fn new(columns: usize) -> Self {
        Self {
            values: Vec::with_capacity(columns),
            _key: PhantomData,
        }
    }

    /// The next column's value: a scalar of the id's own type.
    pub fn scalar<T: ScalarColumn>(&mut self, value: &'k T) {
        self.values.push(value.to_value());
    }

    /// The next column's value: text.
    pub fn text(&mut self, text: &'k str) {
        self.values.push(Value::Text(text.to_owned()));
    }

    /// The next column's value: bytes.
    pub fn bytes(&mut self, bytes: &'k [u8]) {
        self.values.push(Value::Bytes(bytes.to_vec()));
    }
}

/// Why a key cannot identify a row of its id type. A query built from it is
/// refused before it runs, with [`ResultError::Key`](crate::ResultError::Key).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum KeyError {
    /// Text longer than a `VarChar<N>` id holds.
    #[error("the key cannot identify a row: {0}")]
    Text(#[from] TooLong),
    /// Bytes longer than a `VarBinary<N>` id holds.
    #[error("the key cannot identify a row: {0}")]
    Bytes(#[from] BytesTooLong),
    /// Bytes of another length than a `[u8; N]` id holds.
    #[error("the key cannot identify a row: {len} bytes where the id holds exactly {expected}")]
    ByteLength {
        /// The id's length.
        expected: usize,
        /// The key's length.
        len: usize,
    },
    /// A hand-written [`IdArg`] wrote another number of values than the
    /// relation has id columns.
    #[error("the key has {found} values for {expected} id columns")]
    Arity {
        /// The relation's id columns.
        expected: usize,
        /// The values the key wrote.
        found: usize,
    },
}

/// The values of `key` for `columns` id columns.
pub(crate) fn key_values<Id, K: IdArg<Id> + ?Sized>(
    key: &K,
    columns: usize,
) -> Result<Vec<Value>, KeyError> {
    let mut writer = KeyWriter::new(columns);

    key.write_key(&mut writer)?;

    if writer.values.len() != columns {
        return Err(KeyError::Arity {
            expected: columns,
            found: writer.values.len(),
        });
    }

    Ok(writer.values)
}

#[cfg(test)]
mod tests;
