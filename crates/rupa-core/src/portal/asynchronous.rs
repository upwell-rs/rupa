//! Streaming on an async executor: [`Portal`], and its forwarding through
//! [`Tx`], [`SecureTx`] and [`Pooled`].

use std::num::NonZeroUsize;
use std::ops::Deref;

use super::parts;
use crate::asynchronous::{Executor, Tx, TxConnection};
use crate::exec::{Awaited, StreamCompletion};
use crate::fetch::{DecodeStream, Fetch, Stream};
use crate::ir::Statement;
use crate::pool::Pooled;
use crate::query::{Expect, Query};
use crate::row::AsyncRowCursor;
use crate::security::SecureTx;

/// An async executor that streams: `query.execute(&executor)` reads a
/// streamed query's result as the caller polls it, while borrowing the
/// executor.
/// Connections, transactions and pools stream: a pool's result checks a
/// connection out on its first poll and holds it until it is dropped
/// ([`PoolCursor`](crate::asynchronous::PoolCursor)). `Blocking` does not.
///
/// While a result is open, every other statement on the same connection
/// fails at once with [`TxError::Busy`](crate::error::TxError::Busy),
/// including from another task; see [`fetch`](crate::fetch).
///
/// Drivers implement [`cursor`](Self::cursor); decoding and batching are
/// done once, here.
#[diagnostic::on_unimplemented(
    message = "`{Self}` can't stream rows",
    label = "`Blocking` doesn't stream, and a `SingleConnection` streams only when its connection does",
    note = "stream from an async pool, transaction or connection"
)]
pub trait Portal: Executor {
    /// The driver's lazy result; see `sync::Portal::Cursor`. `Send` and
    /// `Unpin` through [`AsyncRowCursor`]. It fails with the executor's own
    /// error, which the streamed result yields unchanged.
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
}

/// An async streamed query: a `Stream` of rows or batches, read through the
/// executor's [`Portal::cursor`]. What `query.execute(&tx)` returns for a
/// streamed query ([`ExecuteRows`](crate::exec::ExecuteRows)), with no
/// `.await`: the statement is sent on its first poll. The stream is `Send`
/// and `Unpin`, so `StreamExt::next` works on it without pinning.
impl<E, R> StreamCompletion<E, R> for Awaited
where
    E: Portal + ?Sized,
    R: Stream<Item: Fetch>,
{
    type Output<'e>
        = DecodeStream<E::Cursor<'e>, R::Item, E::Error>
    where
        E: 'e,
        R: 'e;

    fn stream<'e>(engine: &'e E, query: Query<R>) -> Self::Output<'e>
    where
        R: 'e,
    {
        let batch = query.batch();
        let opened = parts(query)
            .and_then(|(statement, expect, batch)| engine.cursor(statement, expect, batch));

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

/// A checked-out connection streams on itself.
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
