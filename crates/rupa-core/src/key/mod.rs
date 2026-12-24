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
//! | `Vec<u8>`, `Bytes` | `&[u8]`, `&Vec<u8>`, `&Bytes` |
//! | `VarBinary<N>` | `&[u8]`, `&Vec<u8>`, `&Bytes`, `&VarBinary<N>`; longer than `N` is [`KeyError::Bytes`] |
//! | `[u8; N]` | `&[u8]`, `&Vec<u8>`, `&Bytes`, `&[u8; N]`; another length is [`KeyError::ByteLength`] |
//! | `(A, B, ..)`, up to 4 | `&(KA, KB, ..)` of keys for each part: `&("main", "a.b")` |
//!
//! A key that cannot identify a row of its id type is refused when the query
//! runs, before anything is sent, with [`ResultError::Key`](crate::ResultError::Key).
//! It is never truncated.
//!
//! # Copies
//!
//! A borrowed key saves the caller's copy (`&str` needs no `String`).
//! [`KeyWriter`] keeps the borrows the key hands it ([`KeyRefs`]). A query
//! built per call copies them once into [`Value`]s; a repository's lookup
//! by id, built once (upwell-rs/rupa#36), binds them as they are.

mod impls;
mod refs;

use crate::binary::BytesTooLong;
use crate::entity::Entity;
use crate::value::{ScalarColumn, Value, ValueRef};
use crate::varchar::TooLong;

pub use refs::KeyRefs;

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
/// Each method borrows its value for `'k`, the lifetime of the key, and
/// keeps the borrow: nothing is copied until a query built per call needs
/// owned values.
#[derive(Debug)]
pub struct KeyWriter<'k> {
    values: KeyRefs<'k>,
}

impl<'k> KeyWriter<'k> {
    /// A writer with no values yet.
    pub(crate) fn new() -> Self {
        Self {
            values: KeyRefs::new(),
        }
    }

    /// How many columns are written.
    pub(crate) fn len(&self) -> usize {
        self.values.len()
    }

    /// The values written, owned.
    pub(crate) fn into_values(self) -> Vec<Value> {
        self.values.into_owned()
    }

    /// The next column's value: a scalar of the id's own type.
    pub fn scalar<T: ScalarColumn>(&mut self, value: &'k T) {
        self.values.push(value.to_value_ref());
    }

    /// The next column's value: text.
    pub fn text(&mut self, text: &'k str) {
        self.values.push(ValueRef::Text(text));
    }

    /// The next column's value: bytes.
    pub fn bytes(&mut self, bytes: &'k [u8]) {
        self.values.push(ValueRef::Bytes(bytes));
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
    /// A `#[id]` field of a model is `None`: the row is not stored yet, so
    /// it has no key.
    #[error("the value has no key: its `#[id]` field is `None`, so it is not stored yet")]
    Missing,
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

/// The values of `key` for `columns` id columns, borrowed from it.
pub(crate) fn key_refs<Id, K: IdArg<Id> + ?Sized>(
    key: &K,
    columns: usize,
) -> Result<KeyRefs<'_>, KeyError> {
    key_refs_with(columns, |writer| key.write_key(writer))
}

/// The values `write` writes for `columns` id columns, borrowed for `'k`.
pub(crate) fn key_refs_with<'k>(
    columns: usize,
    write: impl FnOnce(&mut KeyWriter<'k>) -> Result<(), KeyError>,
) -> Result<KeyRefs<'k>, KeyError> {
    let mut writer = KeyWriter::new();

    write(&mut writer)?;

    if writer.values.len() != columns {
        return Err(KeyError::Arity {
            expected: columns,
            found: writer.values.len(),
        });
    }

    Ok(writer.values)
}

/// The values of `key` for `columns` id columns, owned.
pub(crate) fn key_values<Id, K: IdArg<Id> + ?Sized>(
    key: &K,
    columns: usize,
) -> Result<Vec<Value>, KeyError> {
    key_refs(key, columns).map(KeyRefs::into_owned)
}

/// The values `key` binds to a lookup of `E` by id built once
/// ([`get_slots`](crate::builder::get_slots), which requires `CanGet`),
/// borrowed from it, or why it identifies no row. Not public API.
#[doc(hidden)]
pub fn get_key<E: Entity>(key: &(impl IdArg<E::Id> + ?Sized)) -> Result<KeyRefs<'_>, KeyError> {
    key_refs(key, E::ID_COLUMNS.len())
}

/// The values of `entity`'s id `id` ([`Entity::id`]): what a delete of the
/// entity built once binds. Not public API.
#[doc(hidden)]
pub fn entity_key<'e, 'k, E: Entity>(
    _entity: &'e E,
    id: &'k E::IdRef<'e>,
) -> Result<KeyRefs<'k>, KeyError> {
    get_key::<E>(id)
}

#[cfg(test)]
mod tests;
