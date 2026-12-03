//! Sans-IO row access. Drivers adapt their native rows to [`Row`] and their
//! result sets to [`RowCursor`] (or, read as they arrive in async code,
//! `AsyncRowCursor`); decoding into Rust types happens here.

mod scalar;

#[cfg(feature = "async")]
use std::task::{Context, Poll};

use crate::error::RowError;
use crate::value::{SqlType, Value};

/// One result row, accessed by position. `ty` is the expected SQL type,
/// taken from the projection; drivers use it to pick a native decoder.
pub trait Row {
    /// The number of columns.
    fn len(&self) -> usize;
    /// Column `index`, decoded as `ty`.
    fn get(&self, index: usize, ty: SqlType) -> Result<Value, RowError>;

    /// Whether the row has no columns.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// A lending iterator over result rows.
///
/// [`Error`](Self::Error) is what reading the next row fails with. A
/// buffered result (an [`Outcome`](crate::exec::Outcome)'s rows) has read
/// its rows already and uses [`RowError`]; a streamed result's cursor
/// (`sync::Portal::Cursor`) reads from the connection and fails with the
/// executor's own error, so a failure mid-stream reaches the caller as the
/// driver reported it.
pub trait RowCursor {
    /// What reading the next row fails with.
    type Error;

    /// Advances to the next row; `None` after the last one.
    fn next_row(&mut self) -> Option<Result<&dyn Row, Self::Error>>;
}

/// A lending stream of result rows: the async counterpart of [`RowCursor`],
/// for a result read from the connection as it is polled. `Unpin`, so it is
/// polled through `&mut self` without pinning.
#[cfg(feature = "async")]
pub trait AsyncRowCursor: Send + Unpin {
    /// What reading the next row fails with: the executor's error, for an
    /// `asynchronous::Portal::Cursor`.
    type Error;

    /// The next row, borrowed until the next call; `Ready(None)` after the
    /// last one. `Pending` wakes `cx` once a row (or the end) has arrived.
    fn poll_next_row(
        &mut self,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<&dyn Row, Self::Error>>>;
}

/// A boxed cursor, as an erased `Portal` returns one.
impl<C: RowCursor + ?Sized> RowCursor for Box<C> {
    type Error = C::Error;

    fn next_row(&mut self) -> Option<Result<&dyn Row, C::Error>> {
        (**self).next_row()
    }
}

/// A boxed cursor, as an erased async `Portal` returns one.
#[cfg(feature = "async")]
impl<C: AsyncRowCursor + ?Sized> AsyncRowCursor for Box<C> {
    type Error = C::Error;

    fn poll_next_row(&mut self, cx: &mut Context<'_>) -> Poll<Option<Result<&dyn Row, C::Error>>> {
        (**self).poll_next_row(cx)
    }
}

/// Rows that are already [`Value`]s, e.g. from the memory backend or a
/// driver that buffers. The type hint is ignored.
impl Row for [Value] {
    fn len(&self) -> usize {
        <[Value]>::len(self)
    }
    fn get(&self, index: usize, _ty: SqlType) -> Result<Value, RowError> {
        <[Value]>::get(self, index)
            .cloned()
            .ok_or(RowError::IndexOutOfRange {
                index,
                len: <[Value]>::len(self),
            })
    }
}

impl Row for Vec<Value> {
    fn len(&self) -> usize {
        self.as_slice().len()
    }
    fn get(&self, index: usize, ty: SqlType) -> Result<Value, RowError> {
        Row::get(self.as_slice(), index, ty)
    }
}

/// Cursor over buffered value rows.
#[derive(Debug, Clone, Default)]
pub struct ValueRows {
    rows: std::vec::IntoIter<Vec<Value>>,
    current: Option<Vec<Value>>,
}

impl ValueRows {
    /// A cursor over `rows`.
    pub fn new(rows: Vec<Vec<Value>>) -> Self {
        Self {
            rows: rows.into_iter(),
            current: None,
        }
    }
}

impl RowCursor for ValueRows {
    type Error = RowError;

    fn next_row(&mut self) -> Option<Result<&dyn Row, RowError>> {
        self.current = Some(self.rows.next()?);
        self.current.as_ref().map(|r| Ok(r as &dyn Row))
    }
}
