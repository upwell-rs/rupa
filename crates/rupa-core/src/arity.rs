//! [`One`] or [`Many`]: how many values a write was given, known at compile
//! time, so that one gives back one id or model and several a `Vec`.

use std::marker::PhantomData;

use crate::error::ResultError;
use crate::value::Value;

/// How many values a write was given: [`One`] or [`Many`]. What was passed
/// decides, not how many values it holds: a list of one is [`Many`].
pub trait Arity: sealed::Sealed + Send + Sync + 'static {
    /// What the write gives back of its values: a `T`, or a `Vec<T>` in the
    /// order they were given.
    type Of<T>;

    /// What is read of `values`, `width` of them for each value written. Not
    /// public API.
    #[doc(hidden)]
    fn read<T>(
        values: Vec<Value>,
        width: usize,
        read: impl FnMut(Vec<Value>) -> Result<T, ResultError>,
    ) -> Result<Self::Of<T>, ResultError>;

    /// `all`, one for each value written. Not public API.
    #[doc(hidden)]
    fn of<T>(all: Vec<T>) -> Result<Self::Of<T>, ResultError>;
}

/// A write of one value: `.values(&value)`.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub enum One {}

/// A write of any number of values: `.values(&list)`, an array or an
/// iterator of references.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub enum Many {}

impl Arity for One {
    type Of<T> = T;

    fn read<T>(
        values: Vec<Value>,
        _width: usize,
        mut read: impl FnMut(Vec<Value>) -> Result<T, ResultError>,
    ) -> Result<T, ResultError> {
        read(values)
    }

    fn of<T>(mut all: Vec<T>) -> Result<T, ResultError> {
        all.pop().ok_or(ResultError::NotFound)
    }
}

impl Arity for Many {
    type Of<T> = Vec<T>;

    fn read<T>(
        values: Vec<Value>,
        width: usize,
        read: impl FnMut(Vec<Value>) -> Result<T, ResultError>,
    ) -> Result<Vec<T>, ResultError> {
        in_rows(values, width).into_iter().map(read).collect()
    }

    fn of<T>(all: Vec<T>) -> Result<Vec<T>, ResultError> {
        Ok(all)
    }
}

/// The marker of a write of `N` values `V` into `E`.
pub(crate) type Marker<E, V, N> = PhantomData<fn() -> (E, V, N)>;

/// `values` as rows of `width` columns.
pub(crate) fn in_rows(values: Vec<Value>, width: usize) -> Vec<Vec<Value>> {
    let mut rows = Vec::with_capacity(values.len() / width);
    let mut values = values.into_iter();

    while values.len() > 0 {
        rows.push(values.by_ref().take(width).collect());
    }

    rows
}

mod sealed {
    //! The supertrait that seals [`Arity`](super::Arity).

    /// Keeps [`Arity`](super::Arity) to the two types here.
    pub trait Sealed {}

    impl Sealed for super::One {}

    impl Sealed for super::Many {}
}
