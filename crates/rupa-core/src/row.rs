//! Sans-IO row access. Drivers adapt their native rows to [`Row`] and their
//! result sets to [`RowCursor`] (or, read as they arrive in async code,
//! `AsyncRowCursor`); decoding into Rust types happens here.

pub(crate) mod scalar;

#[cfg(feature = "async")]
use std::task::{Context, Poll};

use crate::error::RowError;
use crate::exec::Outcome;
use crate::ir::Statement;
use crate::query::Expect;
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
/// buffered result (an [`Outcome`]'s rows) has read
/// its rows already and uses [`RowError`]; a streamed result's cursor
/// (`sync::Portal::Cursor`) reads from the connection and fails with the
/// executor's own error, so a failure mid-stream reaches the caller as the
/// driver reported it.
pub trait RowCursor {
    /// What reading the next row fails with.
    type Error;

    /// Advances to the next row; `None` after the last one.
    fn next_row(&mut self) -> Option<Result<&dyn Row, Self::Error>>;

    /// Runs `statement` on the cursor's connection while the cursor is
    /// open, before or after its last row, and buffers what `expect` asks
    /// for: how a streamed model loads its `#[loaded]` fields between
    /// batches. The connection is busy for every other statement, so this
    /// is the one way to run one beside the rows.
    ///
    /// A cursor whose connection can run a statement while a result is
    /// open runs it at once; one that can't reads the rest of its rows
    /// first and serves them from memory afterwards. `None`: the cursor
    /// can't run statements at all, such as already-buffered rows.
    fn run_beside(
        &mut self,
        statement: &Statement,
        expect: Expect,
    ) -> Option<Result<Outcome, Self::Error>> {
        let _ = (statement, expect);

        None
    }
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

    /// Runs `statement` beside the open rows; see
    /// `RowCursor::run_beside`. It is polled with the same `statement` and
    /// `expect` until it is ready; the cursor keeps the statement in
    /// flight in between. `Ready(None)`: the cursor can't run statements.
    fn poll_beside(
        &mut self,
        cx: &mut Context<'_>,
        statement: &Statement,
        expect: Expect,
    ) -> Poll<Option<Result<Outcome, Self::Error>>> {
        let _ = (cx, statement, expect);

        Poll::Ready(None)
    }

    /// Ends the read-only snapshot the cursor owns, if it owns one
    /// (`asynchronous::Portal::snapshot_cursor`), once every row and every
    /// statement beside them is read: dropping the cursor can't await the
    /// `COMMIT`. A cursor that owns none is ready at once.
    fn poll_end(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        let _ = cx;

        Poll::Ready(Ok(()))
    }
}

/// A boxed cursor, as an erased `Portal` returns one.
impl<C: RowCursor + ?Sized> RowCursor for Box<C> {
    type Error = C::Error;

    fn next_row(&mut self) -> Option<Result<&dyn Row, C::Error>> {
        (**self).next_row()
    }

    fn run_beside(
        &mut self,
        statement: &Statement,
        expect: Expect,
    ) -> Option<Result<Outcome, C::Error>> {
        (**self).run_beside(statement, expect)
    }
}

/// A boxed cursor, as an erased async `Portal` returns one.
#[cfg(feature = "async")]
impl<C: AsyncRowCursor + ?Sized> AsyncRowCursor for Box<C> {
    type Error = C::Error;

    fn poll_next_row(&mut self, cx: &mut Context<'_>) -> Poll<Option<Result<&dyn Row, C::Error>>> {
        (**self).poll_next_row(cx)
    }

    fn poll_beside(
        &mut self,
        cx: &mut Context<'_>,
        statement: &Statement,
        expect: Expect,
    ) -> Poll<Option<Result<Outcome, C::Error>>> {
        (**self).poll_beside(cx, statement, expect)
    }

    fn poll_end(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), C::Error>> {
        (**self).poll_end(cx)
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
