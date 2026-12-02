//! Streaming on an async executor: [`Portal`], and its forwarding through
//! [`Tx`], [`SecureTx`] and [`Pooled`].

use std::num::NonZeroUsize;
use std::ops::Deref;

use super::parts;
use crate::asynchronous::{Executor, Tx, TxConnection};
use crate::fetch::{DecodeStream, Fetch, Stream};
use crate::ir::Statement;
use crate::pool::Pooled;
use crate::query::{Expect, Query};
use crate::row::AsyncRowCursor;
use crate::security::SecureTx;

/// An async executor that streams: [`rows`](Self::rows) reads a streamed
/// query's result as the caller polls it, while borrowing the executor.
/// Connections and transactions stream; pools, `Database`, `BoxExecutor`
/// and `Blocking` do not.
///
/// While a result is open, every other statement on the same connection
/// fails at once with [`TxError::Busy`](crate::error::TxError::Busy),
/// including from another task; see [`fetch`](crate::fetch).
///
/// Drivers implement [`cursor`](Self::cursor); decoding and batching are
/// done once, here.
#[diagnostic::on_unimplemented(
    message = "`{Self}` can't stream rows",
    label = "pools, `Database`, `BoxExecutor` and `Blocking` don't stream",
    note = "stream from a transaction or a checked-out connection: `pool.begin().await?.rows(query)`"
)]
pub trait Portal: Executor {
    /// The driver's lazy result; see `sync::Portal::Cursor`. `Send` and
    /// `Unpin` through [`AsyncRowCursor`]. It fails with the executor's own
    /// error, which [`rows`](Self::rows) yields unchanged.
    type Cursor<'c>: AsyncRowCursor<Error = Self::Error> + 'c
    where
        Self: 'c;

    /// Prepares the result of `statement` as a cursor and marks the
    /// connection busy ([`Gate::read`](crate::tx::Gate::read)) until the
    /// cursor is dropped; see `sync::Portal::cursor`. It does no
    /// I/O, so it is not async: the statement is sent on the cursor's first
    /// poll, and an error then is its first item.
    ///
    /// Dropped before its last row, the cursor cannot await its cleanup: it
    /// records it on the connection, which [`TxConnection::is_dirty`]
    /// reports and the next statement (or a pool's `clean`) performs.
    ///
    /// As in the sync `cursor`, take `read` here; on the first poll, await
    /// [`Gate::idle`](crate::tx::Gate::idle) without holding the
    /// connection, and only then take it and send the statement. Every
    /// other statement holds its [`Running`](crate::tx::Running) guard from
    /// before its check until it released the connection (or its future is
    /// dropped), so it either fails with `Busy` at once or finishes before
    /// the cursor sends anything; see [`Gate`](crate::tx::Gate).
    fn cursor<'c>(
        &'c self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<Self::Cursor<'c>, Self::Error>;

    /// Streams `query`'s result as a stream that borrows this executor for
    /// `'c`. Every failure, opening the result included, is an `Err` item
    /// and the last one. The stream is `Unpin`, so `StreamExt::next` works
    /// on it without pinning.
    ///
    /// ```ignore
    /// let tx = db.begin().await?;
    /// let mut notes = tx.rows(select::<Note>().streamed());
    /// while let Some(note) = notes.next().await {
    ///     let note = note?;
    /// }
    /// ```
    fn rows<'c, R>(
        &'c self,
        query: Query<R>,
    ) -> impl Stream<Item = Result<R::Item, Self::Error>> + Send + Unpin + use<'c, Self, R>
    where
        R: Stream<Item: Fetch>,
    {
        let batch = query.batch();
        let opened = parts(query)
            .and_then(|(statement, expect, batch)| self.cursor(statement, expect, batch));

        DecodeStream::new(opened, batch)
    }
}

/// A transaction streams on its connection, inside the transaction.
impl<C> Portal for Tx<C>
where
    C: Deref<Target: TxConnection + Portal> + Send + Sync,
{
    type Cursor<'c>
        = <C::Target as Portal>::Cursor<'c>
    where
        Self: 'c;

    fn cursor<'c>(
        &'c self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<Self::Cursor<'c>, Self::Error> {
        self.connection().cursor(statement, expect, batch)
    }
}

impl<T: Portal> Portal for SecureTx<T> {
    type Cursor<'c>
        = T::Cursor<'c>
    where
        Self: 'c;

    fn cursor<'c>(
        &'c self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<T::Cursor<'c>, T::Error> {
        self.inner().cursor(statement, expect, batch)
    }
}

/// A checked-out connection streams on itself; the pool it came from does
/// not.
impl<G: Deref<Target: Portal> + Send + Sync> Portal for Pooled<G> {
    type Cursor<'c>
        = <G::Target as Portal>::Cursor<'c>
    where
        Self: 'c;

    fn cursor<'c>(
        &'c self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<Self::Cursor<'c>, Self::Error> {
        (**self).cursor(statement, expect, batch)
    }
}
