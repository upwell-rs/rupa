//! What a repository's streamed methods return: [`RepoIter`] and
//! [`RepoStream`] through the trait, and the unboxed results of
//! `{Trait}Repo`'s own methods, read through the hidden helpers here.

use std::fmt;
use std::marker::PhantomData;
#[cfg(feature = "async")]
use std::pin::Pin;
#[cfg(feature = "async")]
use std::task::{Context, Poll};

#[cfg(feature = "async")]
use futures_util::stream::Stream;

#[cfg(feature = "async")]
use crate::connection::PortalConnection;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::connection::{DynMode, DynPortal};
use crate::error::DatabaseError;
#[cfg(feature = "sync")]
use crate::error::ResultError;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::error::TxError;
#[cfg(feature = "async")]
use crate::exec::Awaited;
use crate::exec::ExecError;
#[cfg(feature = "sync")]
use crate::exec::Execute;
#[cfg(feature = "sync")]
use crate::exec::Immediate;
#[cfg(feature = "sync")]
use crate::fetch::Decode;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::fetch::Peeked;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::fetch::Plan;
#[cfg(feature = "async")]
use crate::fetch::{DecodeStream, Peek};
#[cfg(any(feature = "sync", feature = "async"))]
use crate::fetch::{Fetch, Rows};
#[cfg(any(feature = "sync", feature = "async"))]
use crate::portal::parts;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::query::Query;
#[cfg(feature = "sync")]
use crate::row::RowCursor;
#[cfg(feature = "sync")]
use crate::sync;

/// What a sync repository trait's streamed method returns: an `Iterator`
/// borrowing the repository and the arguments for `'a`, boxed so the trait
/// stays dyn-compatible.
///
/// `#[repository]` declares `fn m(&self, ..) -> impl Iterator<Item = T>`
/// in a trait as `fn m<'rupa>(&'rupa self, ..) -> RepoIter<'rupa, T>`, with
/// every input lifetime tied to `'rupa`. A
/// concrete `{Trait}Repo<C>` returns the unboxed iterator from its own
/// method of the same name instead; only calls through the trait box.
/// Hand-written implementations and mocks declare the trait's signature and
/// return `RepoIter::new(iter)`.
#[must_use = "iterators do nothing unless iterated"]
pub struct RepoIter<'a, T> {
    inner: Box<dyn Iterator<Item = T> + 'a>,
}

impl<'a, T> RepoIter<'a, T> {
    /// Boxes `items`: what a hand-written repository method returns.
    pub fn new(items: impl Iterator<Item = T> + 'a) -> Self {
        Self {
            inner: Box::new(items),
        }
    }
}

impl<T> Iterator for RepoIter<'_, T> {
    type Item = T;

    fn next(&mut self) -> Option<T> {
        self.inner.next()
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}

impl<T> fmt::Debug for RepoIter<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RepoIter").finish_non_exhaustive()
    }
}

/// What an async repository trait's streamed method returns: a `Send`
/// `Stream` borrowing the repository and the arguments for `'a`, boxed so the trait stays
/// dyn-compatible. It is `Unpin`, so `StreamExt::next` reads it without
/// pinning.
///
/// `#[repository]` declares `fn m(&self, ..) -> impl Stream<Item = T>` in a
/// trait as `fn m<'rupa>(&'rupa self, ..) -> RepoStream<'rupa, T>`; see
/// [`RepoIter`].
#[cfg(feature = "async")]
#[must_use = "streams do nothing unless polled"]
pub struct RepoStream<'a, T> {
    inner: Pin<Box<dyn Stream<Item = T> + Send + 'a>>,
}

#[cfg(feature = "async")]
impl<'a, T> RepoStream<'a, T> {
    /// Boxes `items`: what a hand-written repository method returns.
    pub fn new(items: impl Stream<Item = T> + Send + 'a) -> Self {
        Self {
            inner: Box::pin(items),
        }
    }
}

#[cfg(feature = "async")]
impl<T> Stream for RepoStream<'_, T> {
    type Item = T;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<T>> {
        self.inner.as_mut().poll_next(cx)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.inner.size_hint()
    }
}

#[cfg(feature = "async")]
impl<T> fmt::Debug for RepoStream<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RepoStream").finish_non_exhaustive()
    }
}

/// A streamed result whose errors become the repository method's `E`,
/// through [`DatabaseError`]. Not public API: it is what a generated
/// method's `impl Iterator` or `impl Stream` is.
#[doc(hidden)]
pub struct ErrInto<S, E> {
    items: S,
    error: PhantomData<fn() -> E>,
}

#[cfg(any(feature = "sync", feature = "async"))]
impl<S, E> ErrInto<S, E> {
    fn new(items: S) -> Self {
        Self {
            items,
            error: PhantomData,
        }
    }
}

/// The stream is never pinned: it is only reached through `&mut`, and is
/// `Unpin` itself wherever it is polled.
impl<S: Unpin, E> Unpin for ErrInto<S, E> {}

impl<S, T, F, E> Iterator for ErrInto<S, E>
where
    S: Iterator<Item = Result<T, F>>,
    F: ExecError,
    E: From<DatabaseError>,
{
    type Item = Result<T, E>;

    fn next(&mut self) -> Option<Result<T, E>> {
        Some(self.items.next()?.map_err(|e| E::from(e.into_error())))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.items.size_hint()
    }
}

#[cfg(feature = "async")]
impl<S, T, F, E> Stream for ErrInto<S, E>
where
    S: Stream<Item = Result<T, F>> + Unpin,
    F: ExecError,
    E: From<DatabaseError>,
{
    type Item = Result<T, E>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Result<T, E>>> {
        Pin::new(&mut self.get_mut().items)
            .poll_next(cx)
            .map(|next| Some(next?.map_err(|e| E::from(e.into_error()))))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.items.size_hint()
    }
}

/// Streams `query` on a sync portal: what a sync repository's streamed
/// method runs. Not public API.
#[cfg(feature = "sync")]
#[doc(hidden)]
pub fn rows<'c, C, T, E>(
    connection: &'c C,
    query: Query<Rows<T>>,
) -> ErrInto<Decode<C::Cursor<'c>, T, C::Error>, E>
where
    C: sync::Portal + ?Sized,
    T: Fetch + 'c,
{
    ErrInto::new(query.execute(connection))
}

/// Streams `query` on a connection of either mode: what an async
/// repository's streamed method runs. Not public API.
#[cfg(feature = "async")]
#[doc(hidden)]
pub fn stream<'c, C, T, E>(connection: &'c C, query: Query<Rows<T>>) -> ErrInto<C::Items<'c, T>, E>
where
    C: PortalConnection + ?Sized,
    T: Fetch + 'c,
{
    ErrInto::new(connection.stream(query))
}

/// Opens `query` on a connection of either mode by reading its first
/// row: what an async repository's `async fn` streamed method awaits. An
/// error opening the result is the `Err`, as `O`. Not public API.
#[cfg(feature = "async")]
#[doc(hidden)]
pub async fn open_stream<'c, C, T, E, O>(
    connection: &'c C,
    query: Query<Rows<T>>,
) -> Result<ErrInto<Peeked<C::Items<'c, T>, Result<T, C::Error>>, E>, O>
where
    C: PortalConnection + ?Sized,
    T: Fetch + 'c,
    O: From<DatabaseError>,
{
    opened(connection.stream(query)).await
}

/// Opens `query` on a connection of either mode by reading its first
/// row: what an async repository's `async fn` returning a bare
/// `impl Stream` awaits. An error opening the result is its only item. Not
/// public API.
#[cfg(feature = "async")]
#[doc(hidden)]
pub async fn open_stream_inline<'c, C, T, E>(
    connection: &'c C,
    query: Query<Rows<T>>,
) -> ErrInto<Peeked<C::Items<'c, T>, Result<T, C::Error>>, E>
where
    C: PortalConnection + ?Sized,
    T: Fetch + 'c,
{
    ErrInto::new(Peeked::open_inline(connection.stream(query)).await)
}

/// [`open_stream_inline`] on a borrowed async portal, through the trait.
/// Without a portal the only item is [`TxError::CannotStream`]. Not public
/// API.
#[cfg(feature = "async")]
#[doc(hidden)]
pub async fn open_stream_inline_dyn<'c, T, E>(
    portal: Option<&'c dyn DynPortal<Awaited>>,
    query: Query<Rows<T>>,
) -> ErrInto<DynOpened<'c, T>, E>
where
    T: Fetch + 'c,
{
    let (cursor, plan) = open(portal, query);

    ErrInto::new(Peeked::open_inline(DecodeStream::new(cursor, plan)).await)
}

/// Opens `query` on a borrowed async portal by reading its first row: what
/// an async repository trait's `async fn` streamed method awaits through
/// the trait. Without a portal it fails with [`TxError::CannotStream`]. Not
/// public API.
#[cfg(feature = "async")]
#[doc(hidden)]
pub async fn open_stream_dyn<'c, T, E, O>(
    portal: Option<&'c dyn DynPortal<Awaited>>,
    query: Query<Rows<T>>,
) -> Result<ErrInto<DynOpened<'c, T>, E>, O>
where
    T: Fetch + 'c,
    O: From<DatabaseError>,
{
    let (cursor, plan) = open(portal, query);

    opened(DecodeStream::new(cursor, plan)).await
}

/// What [`open_stream_dyn`] reads.
#[cfg(feature = "async")]
type DynOpened<'c, T> = Peeked<
    DecodeStream<<Awaited as DynMode>::Cursor<'c>, T, DatabaseError>,
    Result<T, DatabaseError>,
>;

/// Opens `items`, converting the error it fails to open with into `O`.
#[cfg(feature = "async")]
async fn opened<S, T, F, E, O>(items: S) -> Result<ErrInto<Peeked<S, Result<T, F>>, E>, O>
where
    S: Peek<T, F>,
    F: ExecError,
    O: From<DatabaseError>,
{
    Peeked::open(items)
        .await
        .map(ErrInto::new)
        .map_err(|e| O::from(e.into_error()))
}

/// Opens `query` on `portal`; without one, fails with
/// [`TxError::CannotStream`].
#[cfg(any(feature = "sync", feature = "async"))]
fn open<'c, M: DynMode, T: Fetch>(
    portal: Option<&'c dyn DynPortal<M>>,
    query: Query<Rows<T>>,
) -> (Result<M::Cursor<'c>, DatabaseError>, Plan) {
    let (parts, plan) = parts(query, None);
    let opened = parts
        .map_err(DatabaseError::from)
        .and_then(|parts| portal.ok_or(TxError::CannotStream)?.open_dyn(parts));

    (opened, plan)
}

/// Streams `query` on a borrowed sync portal: what a sync repository
/// trait's streamed method runs through the trait. Without a portal the
/// iterator yields one [`TxError::CannotStream`] error and ends. Not public
/// API.
#[cfg(feature = "sync")]
#[doc(hidden)]
pub fn rows_dyn<'c, T, E>(
    portal: Option<&'c dyn DynPortal<Immediate>>,
    query: Query<Rows<T>>,
) -> ErrInto<Decode<<Immediate as DynMode>::Cursor<'c>, T, DatabaseError>, E>
where
    T: Fetch + 'c,
{
    let (cursor, plan) = open(portal, query);

    ErrInto::new(Decode::new(cursor, plan))
}

/// Opens `query` on a sync portal at once, by reading its first row: what a
/// sync repository's streamed method returning `Result<impl Iterator, O>`
/// runs. An error opening the result is the `Err`, as `O`. Not public API.
#[cfg(feature = "sync")]
#[doc(hidden)]
pub fn open_rows<'c, C, T, E, O>(
    connection: &'c C,
    query: Query<Rows<T>>,
) -> Result<OpenedRows<C::Cursor<'c>, T, C::Error, E>, O>
where
    C: sync::Portal + ?Sized,
    T: Fetch + 'c,
    O: From<DatabaseError>,
{
    opened_now(query.execute(connection))
}

/// [`open_rows`] on a borrowed sync portal, through the trait. Without a
/// portal it fails with [`TxError::CannotStream`]. Not public API.
#[cfg(feature = "sync")]
#[doc(hidden)]
pub fn open_rows_dyn<'c, T, E, O>(
    portal: Option<&'c dyn DynPortal<Immediate>>,
    query: Query<Rows<T>>,
) -> Result<OpenedRows<<Immediate as DynMode>::Cursor<'c>, T, DatabaseError, E>, O>
where
    T: Fetch + 'c,
    O: From<DatabaseError>,
{
    let (cursor, plan) = open(portal, query);

    opened_now(Decode::new(cursor, plan))
}

/// What [`open_rows`] returns: the rows of cursor `C`, decoded into `T`,
/// the first of them already read, with errors `F` converted into `E`.
#[cfg(feature = "sync")]
type OpenedRows<C, T, F, E> = ErrInto<Peeked<Decode<C, T, F>, Result<T, F>>, E>;

/// Opens `items` at once, converting the error it fails to open with into
/// `O`.
#[cfg(feature = "sync")]
fn opened_now<C, T, F, E, O>(items: Decode<C, T, F>) -> Result<OpenedRows<C, T, F, E>, O>
where
    C: RowCursor,
    T: Fetch,
    F: ExecError + From<C::Error> + From<ResultError>,
    O: From<DatabaseError>,
{
    Peeked::open_now(items)
        .map(ErrInto::new)
        .map_err(|e| O::from(e.into_error()))
}

/// Streams `query` on a borrowed async portal: what an async repository
/// trait's streamed method runs through the trait. Without a portal (on
/// `Blocking` or a sync connection) the stream yields one
/// [`TxError::CannotStream`] error and ends. Not public API.
#[cfg(feature = "async")]
#[doc(hidden)]
pub fn stream_dyn<'c, T, E>(
    portal: Option<&'c dyn DynPortal<Awaited>>,
    query: Query<Rows<T>>,
) -> ErrInto<DecodeStream<<Awaited as DynMode>::Cursor<'c>, T, DatabaseError>, E>
where
    T: Fetch + 'c,
{
    let (cursor, plan) = open(portal, query);

    ErrInto::new(DecodeStream::new(cursor, plan))
}
