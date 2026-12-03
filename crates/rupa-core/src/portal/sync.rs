//! Streaming on a sync executor: [`Portal`], and its forwarding through
//! [`Tx`], [`SecureTx`] and [`Pooled`].

use std::num::NonZeroUsize;
use std::ops::Deref;

use super::parts;
use crate::exec::{Immediate, StreamCompletion};
use crate::fetch::{Decode, Fetch};
use crate::ir::Statement;
use crate::pool::Pooled;
use crate::query::{Expect, Query};
use crate::row::RowCursor;
use crate::security::SecureTx;
use crate::sync::{Executor, Tx, TxConnection};

/// A sync executor that streams: `query.execute(&executor)` reads a
/// streamed query's result lazily, as the caller iterates, while borrowing
/// the executor. Connections, transactions and pools stream: a pool's
/// result checks a connection out and holds it until it is dropped
/// ([`PoolCursor`](crate::sync::PoolCursor)).
///
/// While a result is open, every other statement on the same connection
/// fails at once with [`TxError::Busy`](crate::error::TxError::Busy),
/// including from another thread; see [`fetch`](crate::fetch).
///
/// Drivers implement [`cursor`](Self::cursor); decoding and batching are
/// done once, here.
#[diagnostic::on_unimplemented(
    message = "`{Self}` can't stream rows",
    label = "connections, transactions and pools stream",
    note = "an async executor streams with `rupa::asynchronous::Portal`"
)]
pub trait Portal: Executor {
    /// The driver's lazy result. It holds what it reads from (a lock guard,
    /// a statement) and the connection's
    /// [`Reading`](crate::tx::Reading) guard for `'c`. A row it fails to
    /// read (a lost connection, a failed `FETCH`, an error the server
    /// raises mid-result) is the executor's own error, as the buffered
    /// path would return it; the streamed result yields it unchanged.
    type Cursor<'c>: RowCursor<Error = Self::Error> + 'c
    where
        Self: 'c;

    /// Runs `statement` and returns its rows as a cursor, marking the
    /// connection busy ([`Gate::read`](crate::tx::Gate::read)) until the
    /// cursor is dropped. `batch` is the batch size when the items
    /// are batches: a hint for how many rows to fetch at a time.
    ///
    /// Dropped before its last row, the cursor leaves the connection ready
    /// for its next statement; if it cannot, it poisons the connection.
    ///
    /// Take `read`, then wait for the statements that passed their busy
    /// check ([`Gate::wait_idle`](crate::tx::Gate::wait_idle)) without
    /// holding the connection, and only then take it, send the statement
    /// and read. Every other statement holds its
    /// [`Running`](crate::tx::Running) guard from before its check until it
    /// released the connection. So a statement either fails with `Busy` at
    /// once or finishes before the cursor sends anything, and never waits
    /// for a cursor; see [`Gate`](crate::tx::Gate).
    fn cursor<'c>(
        &'c self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<Self::Cursor<'c>, Self::Error>;
}

/// A sync streamed query: an `Iterator` of rows or batches, read through the
/// executor's [`Portal::cursor`]. What `query.execute(&tx)` returns for a
/// streamed query ([`ExecuteRows`](crate::exec::ExecuteRows)).
impl<E, R> StreamCompletion<E, R> for Immediate
where
    E: Portal + ?Sized,
    R: Iterator<Item: Fetch>,
{
    type Output<'e>
        = Decode<E::Cursor<'e>, R::Item, E::Error>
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

        Decode::new(opened, batch)
    }
}

/// A transaction streams on its connection, inside the transaction.
impl<C> Portal for Tx<C>
where
    C: Deref<Target: TxConnection + Portal>,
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
impl<G: Deref<Target: Portal>> Portal for Pooled<G> {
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
