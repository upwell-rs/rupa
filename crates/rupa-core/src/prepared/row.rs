//! [`RowRefs`]: the values one call binds to a statement built once, held
//! inline while they fit.

use std::mem;

use crate::key::KeyError;
use crate::value::{Value, ValueRef};

/// Values held without allocating by a [`RowRefs`]; a longer row moves to the
/// heap.
const ROW: usize = 16;

/// Borrowed values in order, the first `N` held inline: what [`RowRefs`] and
/// [`KeyRefs`](crate::key::KeyRefs) keep.
#[derive(Debug, Clone)]
pub(crate) enum Refs<'v, const N: usize> {
    /// The first `.1` of the array.
    Inline([ValueRef<'v>; N], usize),
    /// More than fit inline.
    Spilled(Vec<ValueRef<'v>>),
}

/// What fills an inline slot not written yet.
fn unwritten<'v, const N: usize>() -> [ValueRef<'v>; N] {
    std::array::from_fn(|_| ValueRef::Bool(false))
}

impl<'v, const N: usize> Refs<'v, N> {
    /// No values yet.
    pub(crate) fn new() -> Self {
        Self::Inline(unwritten(), 0)
    }

    /// Appends the next value.
    pub(crate) fn push(&mut self, value: ValueRef<'v>) {
        match self {
            Self::Inline(values, len) if *len < N => {
                values[*len] = value;
                *len += 1;
            }
            Self::Inline(values, _) => {
                let mut spilled = Vec::with_capacity(N * 2);

                spilled.extend(mem::replace(values, unwritten()));
                spilled.push(value);
                *self = Self::Spilled(spilled);
            }
            Self::Spilled(values) => values.push(value),
        }
    }

    /// The values, in order.
    pub(crate) fn as_slice(&self) -> &[ValueRef<'v>] {
        match self {
            Self::Inline(values, len) => &values[..*len],
            Self::Spilled(values) => values,
        }
    }

    /// The values, moved out in order.
    pub(crate) fn into_values(self) -> impl Iterator<Item = ValueRef<'v>> {
        let (inline, spilled) = match self {
            Self::Inline(values, len) => (Some(values.into_iter().take(len)), None),
            Self::Spilled(values) => (None, Some(values.into_iter())),
        };

        inline
            .into_iter()
            .flatten()
            .chain(spilled.into_iter().flatten())
    }

    /// The values as owned [`Value`]s, in order.
    pub(crate) fn into_owned(self) -> Vec<Value> {
        self.into_values().map(ValueRef::into_value).collect()
    }
}

/// The values one call binds to a write built once, borrowed from what it
/// writes: an insert's row, an update's assignments and key. Up to sixteen
/// are held inline, so binding allocates nothing for them. Not public API.
#[doc(hidden)]
#[derive(Debug, Clone)]
pub struct RowRefs<'v>(Refs<'v, ROW>);

impl<'v> RowRefs<'v> {
    /// How many values there are.
    pub(crate) fn len(&self) -> usize {
        self.0.as_slice().len()
    }

    /// The values in order, or why the row's key identifies no row.
    pub fn slice<'a>(
        row: &'a Result<RowRefs<'v>, KeyError>,
    ) -> Result<&'a [ValueRef<'v>], KeyError> {
        match row {
            Ok(row) => Ok(row.0.as_slice()),
            Err(error) => Err(error.clone()),
        }
    }
}

impl<'v> FromIterator<ValueRef<'v>> for RowRefs<'v> {
    fn from_iter<I: IntoIterator<Item = ValueRef<'v>>>(values: I) -> Self {
        let mut refs = Refs::new();

        values.into_iter().for_each(|value| refs.push(value));

        Self(refs)
    }
}

impl<'v> Extend<ValueRef<'v>> for RowRefs<'v> {
    fn extend<I: IntoIterator<Item = ValueRef<'v>>>(&mut self, values: I) {
        values.into_iter().for_each(|value| self.0.push(value));
    }
}
