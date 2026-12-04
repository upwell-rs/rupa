//! Decoding a driver's cursor into a streamed result's items: `Decode`
//! for a sync cursor, `DecodeStream` for an async one. Both decode one
//! row at a time, so they hold at most one batch.
//!
//! A cursor fails with its own error (a portal's cursor with the
//! executor's), which becomes the item's error through `From`; for a
//! portal that is the identity, so a driver error reaches the caller as
//! the driver reported it. A row that fails to decode is a
//! [`ResultError`], converted the same way.

#[cfg(feature = "sync")]
use std::iter::FusedIterator;
use std::mem;
use std::num::NonZeroUsize;
use std::ops::ControlFlow;
#[cfg(feature = "async")]
use std::pin::Pin;
#[cfg(feature = "async")]
use std::task::{Context, Poll};

use super::Fetch;
use crate::entity::FromRow;
use crate::error::ResultError;
#[cfg(feature = "async")]
use crate::row::AsyncRowCursor;
use crate::row::Row;
#[cfg(feature = "sync")]
use crate::row::RowCursor;

/// Where a streamed result is: reading its cursor, holding the error that
/// opening it failed with, or finished (the cursor dropped, which releases
/// the connection).
enum State<C, E> {
    Open(C),
    Failed(E),
    Done,
}

impl<C, E> State<C, E> {
    /// The item of a result that is not open: the error it failed to open
    /// with, once, then nothing.
    fn end<T>(&mut self) -> Option<Result<T, E>> {
        match mem::replace(self, State::Done) {
            State::Failed(error) => Some(Err(error)),
            State::Open(_) | State::Done => None,
        }
    }

    /// [`end`](Self::end) for a result opened before it is read: the error
    /// it failed to open with is the `Err`.
    fn end_opened<T>(&mut self) -> Result<Option<Result<T, E>>, E> {
        match self.end() {
            Some(Err(error)) => Err(error),
            item => Ok(item),
        }
    }

    /// The first read of a result opened before it is read: a failure to
    /// read the first row is the `Err`, and ends the result; otherwise the
    /// item that row completed is kept, decode error included (`None` when
    /// it completed none, or the result is empty).
    fn opened<T>(&mut self, read: Result<Read<T, E>, E>) -> Result<Option<Result<T, E>>, E> {
        let read = read.inspect_err(|_| *self = State::Done)?;

        match self.after(read) {
            ControlFlow::Continue(()) => Ok(None),
            ControlFlow::Break(item) => Ok(item),
        }
    }

    /// Ends the result after its last item or its error; reads on after a
    /// row that completed no item.
    fn after<T>(&mut self, read: Read<T, E>) -> ControlFlow<Option<Result<T, E>>> {
        let item = match read {
            Read::More => return ControlFlow::Continue(()),
            Read::Item(item) => return ControlFlow::Break(Some(Ok(item))),
            Read::End(last) => last.map(Ok),
            Read::Failed(error) => Some(Err(error)),
        };

        *self = State::Done;

        ControlFlow::Break(item)
    }
}

/// What one read from the cursor gave.
enum Read<T, E> {
    /// A row that completed no item yet.
    More,
    /// A completed item.
    Item(T),
    /// The end of the rows, with the last, shorter batch if one is left.
    End(Option<T>),
    /// The row could not be read or decoded.
    Failed(E),
}

/// The rows of the item being built, and how many make one.
struct Group<T: Fetch> {
    pending: Vec<T::Row>,
    size: usize,
}

impl<T: Fetch> Group<T> {
    fn new(batch: Option<NonZeroUsize>) -> Self {
        Self {
            pending: Vec::new(),
            size: batch.map_or(1, NonZeroUsize::get),
        }
    }

    /// [`read`](Self::read) for the first row of a result opened before it
    /// is read: a failure to read that row is the `Err`, apart from a
    /// failure to decode it.
    fn read_first<C, E>(&mut self, next: Option<Result<&dyn Row, C>>) -> Result<Read<T, E>, E>
    where
        E: From<C> + From<ResultError>,
    {
        match next {
            Some(Err(error)) => Err(E::from(error)),
            next => Ok(self.read(next)),
        }
    }

    /// Decodes what the cursor returned. A failure, to read the row or to
    /// decode it, discards the batch it interrupted.
    fn read<C, E>(&mut self, next: Option<Result<&dyn Row, C>>) -> Read<T, E>
    where
        E: From<C> + From<ResultError>,
    {
        let decoded = match next {
            None => return Read::End(T::finish(&mut self.pending)),
            Some(Err(error)) => Err(E::from(error)),
            Some(Ok(row)) => T::Row::from_row(row).map_err(E::from),
        };

        match decoded {
            Ok(row) => T::push(&mut self.pending, row, self.size).map_or(Read::More, Read::Item),
            Err(error) => {
                self.pending = Vec::new();

                Read::Failed(error)
            }
        }
    }
}

/// A sync streamed result: the items `T` decoded from the driver's cursor
/// `C`, with `E` the executor's error. What `query.execute(&tx)` returns
/// for a streamed query on a sync executor.
///
/// It ends after the last row or the first error, and drops the cursor
/// then, which releases the connection before the iterator itself is
/// dropped.
#[cfg(feature = "sync")]
pub struct Decode<C, T: Fetch, E> {
    state: State<C, E>,
    group: Group<T>,
}

#[cfg(feature = "sync")]
impl<C, T: Fetch, E> Decode<C, T, E> {
    /// Decodes the cursor `opened`, or yields the error opening it failed
    /// with. `batch` is the batch size, for batches of a size set at run
    /// time.
    pub(crate) fn new(opened: Result<C, E>, batch: Option<NonZeroUsize>) -> Self {
        Self {
            state: opened.map_or_else(State::Failed, State::Open),
            group: Group::new(batch),
        }
    }
}

#[cfg(feature = "sync")]
impl<C, T, E> Iterator for Decode<C, T, E>
where
    C: RowCursor,
    T: Fetch,
    E: From<C::Error> + From<ResultError>,
{
    type Item = Result<T, E>;

    fn next(&mut self) -> Option<Result<T, E>> {
        loop {
            let State::Open(cursor) = &mut self.state else {
                return self.state.end();
            };
            let read = self.group.read(cursor.next_row());

            if let ControlFlow::Break(item) = self.state.after(read) {
                return item;
            }
        }
    }
}

#[cfg(feature = "sync")]
impl<C, T, E> Decode<C, T, E>
where
    C: RowCursor,
    T: Fetch,
    E: From<C::Error> + From<ResultError>,
{
    /// Reads the first row now: what calling a sync repository's opened
    /// streamed method does. An error opening the result or reading its
    /// first row is the `Err`, and the result ends; otherwise the item the
    /// row completed is kept to yield first (a decode error included), or
    /// `None` when it completed none or there are no rows.
    pub(crate) fn first(&mut self) -> Result<Option<Result<T, E>>, E> {
        let State::Open(cursor) = &mut self.state else {
            return self.state.end_opened();
        };
        let read = self.group.read_first(cursor.next_row());

        self.state.opened(read)
    }
}

#[cfg(feature = "sync")]
impl<C, T, E> FusedIterator for Decode<C, T, E>
where
    C: RowCursor,
    T: Fetch,
    E: From<C::Error> + From<ResultError>,
{
}

/// An async streamed result: the items `T` decoded from the driver's cursor
/// `C`, with `E` the executor's error. What `query.execute(&tx)` returns
/// for a streamed query on an async executor; it ends as `Decode` does.
#[cfg(feature = "async")]
pub struct DecodeStream<C, T: Fetch, E> {
    state: State<C, E>,
    group: Group<T>,
}

#[cfg(feature = "async")]
impl<C, T: Fetch, E> DecodeStream<C, T, E> {
    /// Decodes the cursor `opened`, or yields the error opening it failed
    /// with; see `Decode::new`.
    pub(crate) fn new(opened: Result<C, E>, batch: Option<NonZeroUsize>) -> Self {
        Self {
            state: opened.map_or_else(State::Failed, State::Open),
            group: Group::new(batch),
        }
    }
}

#[cfg(feature = "async")]
impl<C, T, E> DecodeStream<C, T, E>
where
    C: AsyncRowCursor,
    T: Fetch,
    E: From<C::Error> + From<ResultError>,
{
    /// Reads the first row: what awaiting a result opens. An error opening
    /// the result or reading its first row is the `Err`, and the result
    /// ends; otherwise the item the row completed is kept, decoded, as the
    /// one to yield first (a decode error included), or `None` when it
    /// completed none (the first row of a batch) or there are no rows.
    pub(crate) fn poll_first(
        &mut self,
        cx: &mut Context<'_>,
    ) -> Poll<Result<Option<Result<T, E>>, E>> {
        let State::Open(cursor) = &mut self.state else {
            return Poll::Ready(self.state.end_opened());
        };
        let read = match cursor.poll_next_row(cx) {
            Poll::Pending => return Poll::Pending,
            Poll::Ready(next) => self.group.read_first(next),
        };

        Poll::Ready(self.state.opened(read))
    }
}

/// Nothing is ever pinned but the cursor, which is `Unpin` (as every
/// [`AsyncRowCursor`] is).
#[cfg(feature = "async")]
impl<C: Unpin, T: Fetch, E> Unpin for DecodeStream<C, T, E> {}

#[cfg(feature = "async")]
impl<C, T, E> futures_util::stream::Stream for DecodeStream<C, T, E>
where
    C: AsyncRowCursor,
    T: Fetch,
    E: From<C::Error> + From<ResultError>,
{
    type Item = Result<T, E>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Result<T, E>>> {
        let this = self.get_mut();

        loop {
            let State::Open(cursor) = &mut this.state else {
                return Poll::Ready(this.state.end());
            };
            let read = match cursor.poll_next_row(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(next) => this.group.read(next),
            };

            if let ControlFlow::Break(item) = this.state.after(read) {
                return Poll::Ready(item);
            }
        }
    }
}

/// A sync streamed result read as a `Stream`: each poll reads the next item
/// at once, so it is always ready. What a sync connection's
/// [`PortalConnection::stream`](crate::connection::PortalConnection::stream)
/// returns, for code (an async repository) written for both modes.
#[cfg(all(feature = "sync", feature = "async"))]
#[derive(Debug)]
pub struct SyncStream<I>(I);

#[cfg(all(feature = "sync", feature = "async"))]
impl<I> SyncStream<I> {
    /// Reads `items` as a stream.
    pub(crate) fn new(items: I) -> Self {
        Self(items)
    }

    /// The iterator read as a stream.
    pub(crate) fn inner_mut(&mut self) -> &mut I {
        &mut self.0
    }
}

/// The iterator is never pinned: it is only reached through `&mut`.
#[cfg(all(feature = "sync", feature = "async"))]
impl<I> Unpin for SyncStream<I> {}

#[cfg(all(feature = "sync", feature = "async"))]
impl<I: Iterator> futures_util::stream::Stream for SyncStream<I> {
    type Item = I::Item;

    fn poll_next(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Option<I::Item>> {
        Poll::Ready(self.get_mut().0.next())
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.0.size_hint()
    }
}
