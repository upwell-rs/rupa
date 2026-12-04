//! Opening a streamed result by awaiting it: [`Peek`], which reads its
//! first row, and [`Peeked`], the result that yields that row's item first.

use std::future::poll_fn;
use std::pin::Pin;
use std::task::{Context, Poll};

use futures_util::stream::Stream;

#[cfg(feature = "sync")]
use super::Decode;
#[cfg(feature = "sync")]
use super::SyncStream;
use super::{DecodeStream, Fetch};
use crate::error::ResultError;
use crate::row::AsyncRowCursor;
#[cfg(feature = "sync")]
use crate::row::RowCursor;

/// A streamed result that can be opened before it is read: what a
/// connection's `PortalConnection::stream` returns. Not public API.
#[doc(hidden)]
pub trait Peek<T, E>: Stream<Item = Result<T, E>> + Unpin {
    /// Reads the first row: an error opening the result or reading that
    /// row is the `Err`; otherwise the item the row completed, if any, to
    /// yield first, a decode error included.
    fn poll_first(&mut self, cx: &mut Context<'_>) -> Poll<Result<Option<Result<T, E>>, E>>;
}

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
#[cfg(feature = "sync")]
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

/// A streamed result opened by awaiting it: the item its first row
/// completed, then the rest. Not public API: it is what an awaited
/// repository stream reads.
#[doc(hidden)]
#[derive(Debug)]
pub struct Peeked<S, I> {
    first: Option<I>,
    rest: S,
}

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
}

/// Nothing is ever pinned: the rest is `Unpin`, and the first item is
/// only moved out.
impl<S: Unpin, I> Unpin for Peeked<S, I> {}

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
        let (low, high) = self.rest.size_hint();
        let first = usize::from(self.first.is_some());

        (
            low.saturating_add(first),
            high.and_then(|high| high.checked_add(first)),
        )
    }
}
