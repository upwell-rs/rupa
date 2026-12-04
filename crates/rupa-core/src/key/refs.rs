//! [`KeyRefs`]: a key's id column values, borrowed from it.

use std::mem;

use super::KeyError;
use crate::value::{Value, ValueRef};

/// Id columns held without allocating; a longer key moves to the heap.
const INLINE: usize = 4;

/// The id column values a key wrote, borrowed from the key: the values a
/// statement built once binds for a lookup by id. Up to four are held
/// inline, so a lookup allocates nothing for them.
#[derive(Debug, Clone)]
pub struct KeyRefs<'k>(Refs<'k>);

/// Where [`KeyRefs`] holds its values.
#[derive(Debug, Clone)]
enum Refs<'k> {
    /// The first `.1` of the array.
    Inline([ValueRef<'k>; INLINE], usize),
    /// More than fit inline.
    Spilled(Vec<ValueRef<'k>>),
}

/// What fills an inline slot not written yet.
fn unwritten<'k>() -> [ValueRef<'k>; INLINE] {
    std::array::from_fn(|_| ValueRef::Bool(false))
}

impl<'k> KeyRefs<'k> {
    /// No values yet.
    pub(crate) fn new() -> Self {
        Self(Refs::Inline(unwritten(), 0))
    }

    /// Appends the next column's value.
    pub(crate) fn push(&mut self, value: ValueRef<'k>) {
        match &mut self.0 {
            Refs::Inline(values, len) if *len < INLINE => {
                values[*len] = value;
                *len += 1;
            }
            Refs::Inline(values, _) => {
                let mut spilled = Vec::with_capacity(INLINE * 2);

                spilled.extend(mem::replace(values, unwritten()));
                spilled.push(value);
                self.0 = Refs::Spilled(spilled);
            }
            Refs::Spilled(values) => values.push(value),
        }
    }

    /// The values, in id column order.
    pub fn as_slice(&self) -> &[ValueRef<'k>] {
        match &self.0 {
            Refs::Inline(values, len) => &values[..*len],
            Refs::Spilled(values) => values,
        }
    }

    /// The values as owned [`Value`]s, in id column order: what a query
    /// built per call holds.
    pub(crate) fn into_owned(self) -> Vec<Value> {
        match self.0 {
            Refs::Inline(values, len) => values
                .into_iter()
                .take(len)
                .map(ValueRef::into_value)
                .collect(),
            Refs::Spilled(values) => values.into_iter().map(ValueRef::into_value).collect(),
        }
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
