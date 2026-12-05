//! [`KeyRefs`]: a key's id column values, borrowed from it.

use super::KeyError;
use crate::prepared::row::Refs;
use crate::value::{Value, ValueRef};

/// Id columns held without allocating; a longer key moves to the heap.
const INLINE: usize = 4;

/// The id column values a key wrote, borrowed from the key: the values a
/// statement built once binds for a lookup by id. Up to four are held
/// inline, so a lookup allocates nothing for them.
#[derive(Debug, Clone)]
pub struct KeyRefs<'k>(Refs<'k, INLINE>);

impl<'k> KeyRefs<'k> {
    /// No values yet.
    pub(crate) fn new() -> Self {
        Self(Refs::new())
    }

    /// Appends the next column's value.
    pub(crate) fn push(&mut self, value: ValueRef<'k>) {
        self.0.push(value);
    }

    /// The values, in id column order.
    pub fn as_slice(&self) -> &[ValueRef<'k>] {
        self.0.as_slice()
    }

    /// The values, moved out in id column order.
    pub(crate) fn into_values(self) -> impl Iterator<Item = ValueRef<'k>> {
        self.0.into_values()
    }

    /// The values as owned [`Value`]s, in id column order: what a query
    /// built per call holds.
    pub(crate) fn into_owned(self) -> Vec<Value> {
        self.0.into_owned()
    }

    /// How many values were written.
    pub(crate) fn len(&self) -> usize {
        self.as_slice().len()
    }

    /// The values of a key, or why it identifies no row: what a statement
    /// built once binds for a lookup by id. Not public API.
    #[doc(hidden)]
    pub fn slice<'a>(
        key: &'a Result<KeyRefs<'k>, KeyError>,
    ) -> Result<&'a [ValueRef<'k>], KeyError> {
        match key {
            Ok(refs) => Ok(refs.as_slice()),
            Err(error) => Err(error.clone()),
        }
    }
}
