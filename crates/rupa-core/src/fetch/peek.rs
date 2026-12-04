//! Opening a streamed result before it is read: [`Peek`], which reads its
//! first row when awaited, `Decode::first`, which reads it at once, and
//! [`Peeked`], the result that yields that row's item first.

#[cfg(feature = "async")]
use std::future::poll_fn;
#[cfg(feature = "async")]
use std::pin::Pin;
#[cfg(feature = "async")]
use std::task::{Context, Poll};

#[cfg(feature = "async")]
use futures_util::stream::Stream;

#[cfg(feature = "sync")]
use super::Decode;
#[cfg(feature = "async")]
use super::DecodeStream;
use super::Fetch;
#[cfg(all(feature = "sync", feature = "async"))]
use super::SyncStream;
use crate::error::ResultError;
#[cfg(feature = "async")]
use crate::row::AsyncRowCursor;
#[cfg(feature = "sync")]
use crate::row::RowCursor;

/// A streamed result that can be opened before it is read: what a
/// connection's `PortalConnection::stream` returns. Not public API.
#[cfg(feature = "async")]
#[doc(hidden)]
pub trait Peek<T, E>: Stream<Item = Result<T, E>> + Unpin {
    /// Reads the first row: an error opening the result or reading that
    /// row is the `Err`, after which the result is ended; otherwise the
    /// item the row completed, if any, to yield first, a decode error
    /// included.
    fn poll_first(&mut self, cx: &mut Context<'_>) -> Poll<Result<Option<Result<T, E>>, E>>;
}

#[cfg(feature = "async")]
impl<C, T, E> Peek<T, E> for DecodeStream<C, T, E>
where
    C: AsyncRowCursor,
    T: Fetch,
    E: From<C::Error> + From<ResultError>,
{
    fn poll_first(&mut self, cx: &mut Context<'_>) -> Poll<Result<Option<Result<T, E>>, E>> {
        DecodeStream::poll_first(self, cx)
    }
}

/// A sync result's first row is read at once.
#[cfg(all(feature = "sync", feature = "async"))]
impl<C, T, E> Peek<T, E> for SyncStream<Decode<C, T, E>>
where
    C: RowCursor,
    T: Fetch,
    E: From<C::Error> + From<ResultError>,
{
    fn poll_first(&mut self, _cx: &mut Context<'_>) -> Poll<Result<Option<Result<T, E>>, E>> {
        Poll::Ready(self.inner_mut().first())
    }
}

/// A streamed result opened before it is read: the item its first row
/// completed, then the rest. Not public API: it is what an opened
/// repository stream or iterator reads.
#[doc(hidden)]
#[derive(Debug)]
pub struct Peeked<S, I> {
    first: Option<I>,
    rest: S,
}

#[cfg(feature = "async")]
impl<S, T, E> Peeked<S, Result<T, E>>
where
    S: Peek<T, E>,
{
    /// Opens `items`: sends its statement and reads its first row. Fails
    /// with what opening it or reading that row failed with.
    pub async fn open(mut items: S) -> Result<Self, E> {
        let first = poll_fn(|cx| items.poll_first(cx)).await?;

        Ok(Self { first, rest: items })
    }

    /// [`open`](Self::open), yielding what opening `items` failed with as
    /// its only item: the result is ended after it.
    pub async fn open_inline(mut items: S) -> Self {
        let first = poll_fn(|cx| items.poll_first(cx)).await;

        Self {
            first: first.unwrap_or_else(|error| Some(Err(error))),
            rest: items,
        }
    }
}

#[cfg(feature = "sync")]
impl<C, T, E> Peeked<Decode<C, T, E>, Result<T, E>>
where
    C: RowCursor,
    T: Fetch,
    E: From<C::Error> + From<ResultError>,
{
    /// Opens `items` at once: sends its statement and reads its first row.
    /// Fails with what opening it or reading that row failed with.
    pub fn open_now(mut items: Decode<C, T, E>) -> Result<Self, E> {
        let first = items.first()?;

        Ok(Self { first, rest: items })
    }
}

impl<S, I> Peeked<S, I> {
    /// [`size_hint`](Iterator::size_hint) of the rest, counting the first
    /// item.
    fn hint(&self, (low, high): (usize, Option<usize>)) -> (usize, Option<usize>) {
        let first = usize::from(self.first.is_some());

        (
            low.saturating_add(first),
            high.and_then(|high| high.checked_add(first)),
        )
    }
}

/// Nothing is ever pinned: the rest is `Unpin`, and the first item is
/// only moved out.
impl<S: Unpin, I> Unpin for Peeked<S, I> {}

#[cfg(feature = "async")]
impl<S, I> Stream for Peeked<S, I>
where
    S: Stream<Item = I> + Unpin,
{
    type Item = I;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<I>> {
        let this = self.get_mut();

        if let Some(first) = this.first.take() {
            return Poll::Ready(Some(first));
        }

        Pin::new(&mut this.rest).poll_next(cx)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.hint(self.rest.size_hint())
    }
}

impl<S, I> Iterator for Peeked<S, I>
where
    S: Iterator<Item = I>,
{
    type Item = I;

    fn next(&mut self) -> Option<I> {
        self.first.take().or_else(|| self.rest.next())
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.hint(self.rest.size_hint())
    }
}
