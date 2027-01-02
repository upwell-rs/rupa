//! [`KeyWriter`], which a key writes its id column values into.

use crate::value::{ScalarColumn, Value, ValueRef};

#[cfg(doc)]
use super::IdArg;
use super::KeyRefs;

/// Receives the id column values of a key ([`IdArg::write_key`]), in
/// `Relation::ID_COLUMNS` order.
///
/// Each method borrows its value for `'k`, the lifetime of the key, and
/// keeps the borrow: nothing is copied until a query built per call needs
/// owned values.
#[derive(Debug)]
pub struct KeyWriter<'k> {
    pub(super) values: KeyRefs<'k>,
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
