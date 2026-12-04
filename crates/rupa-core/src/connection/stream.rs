//! [`PortalConnection`]: a [`Connection`] that streams, in either mode, as
//! a `Stream`. What an async repository's streamed methods run on.

use futures_util::stream::Stream;

use super::{Connection, Mode};
use crate::asynchronous;
#[cfg(feature = "sync")]
use crate::exec::Immediate;
use crate::exec::{Awaited, Engine, Execute};
#[cfg(feature = "sync")]
use crate::fetch::{Decode, SyncStream};
use crate::fetch::{DecodeStream, Fetch, Peek, Rows};
use crate::query::Query;
#[cfg(feature = "sync")]
use crate::sync;

/// A connection that streams, in either mode: a transaction or a
/// checked-out connection, sync or async, or a reference or smart pointer
/// to one. [`stream`](Self::stream) reads a streamed query as a `Stream`
/// that borrows the connection, with the busy contract of each mode's
/// `Portal`.
///
/// On a sync connection the stream reads each item while it is polled, so
/// it is always ready and never waits; it is not `Send` when the driver's
/// cursor holds a lock guard. Code that knows its mode uses `query.execute`
/// directly.
///
/// Drivers do not implement this trait: it follows from each mode's
/// `Portal`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` can't stream rows",
    label = "`Blocking` doesn't stream, and a `SingleConnection` streams only when its connection does",
    note = "stream from a pool, a transaction or a checked-out connection of the repository's mode"
)]
pub trait PortalConnection: Connection {
    /// The stream of `T` that [`stream`](Self::stream) returns. It can be
    /// opened before it is read ([`Peek`]): what an async repository's
    /// `async fn` streamed methods await.
    type Items<'c, T: Fetch + 'c>: Stream<Item = Result<T, Self::Error>>
        + Peek<T, Self::Error>
        + Unpin
        + 'c
    where
        Self: 'c;

    /// Streams `query`'s result, borrowing this connection. Every failure,
    /// opening the result included, is an `Err` item and the last one.
    fn stream<'c, T: Fetch + 'c>(&'c self, query: Query<Rows<T>>) -> Self::Items<'c, T>;
}

/// How engines of one mode stream. Implemented by `Immediate` for sync
/// portals and by `Awaited` for async ones; not public API.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{E}` can't stream rows",
    label = "`Blocking` doesn't stream, and a `SingleConnection` streams only when its connection does",
    note = "stream from a pool, a transaction or a checked-out connection of the repository's mode"
)]
pub trait StreamMode<E: ?Sized>: Mode<E> {
    /// [`PortalConnection::Items`].
    type Items<'c, T: Fetch + 'c>: Stream<Item = Result<T, Self::Error>>
        + Peek<T, Self::Error>
        + Unpin
        + 'c
    where
        E: 'c;

    /// [`PortalConnection::stream`] on `engine`.
    fn stream<'c, T: Fetch + 'c>(engine: &'c E, query: Query<Rows<T>>) -> Self::Items<'c, T>;
}

#[cfg(feature = "sync")]
impl<E: sync::Portal + sync::Transactional + ?Sized> StreamMode<E> for Immediate {
    type Items<'c, T: Fetch + 'c>
        = SyncStream<Decode<E::Cursor<'c>, T, E::Error>>
    where
        E: 'c;

    fn stream<'c, T: Fetch + 'c>(engine: &'c E, query: Query<Rows<T>>) -> Self::Items<'c, T> {
        SyncStream::new(query.execute(engine))
    }
}

impl<E: asynchronous::Portal + asynchronous::Transactional + ?Sized> StreamMode<E> for Awaited {
    type Items<'c, T: Fetch + 'c>
        = DecodeStream<E::Cursor<'c>, T, E::Error>
    where
        E: 'c;

    fn stream<'c, T: Fetch + 'c>(engine: &'c E, query: Query<Rows<T>>) -> Self::Items<'c, T> {
        query.execute(engine)
    }
}

impl<E> PortalConnection for E
where
    E: Engine + ?Sized,
    <E as Engine>::Mode: StreamMode<E>,
{
    type Items<'c, T: Fetch + 'c>
        = <<E as Engine>::Mode as StreamMode<E>>::Items<'c, T>
    where
        Self: 'c;

    fn stream<'c, T: Fetch + 'c>(&'c self, query: Query<Rows<T>>) -> Self::Items<'c, T> {
        <<E as Engine>::Mode as StreamMode<E>>::stream(self, query)
    }
}
