//! Streaming on a sync executor: [`Portal`], and its forwarding through
//! [`SecureTx`] and [`Pooled`]; a transaction's is in [`tx`](super::tx).

use std::num::NonZeroUsize;
use std::ops::Deref;

use super::{Parts, parts};
use crate::dialect::Dialect;
use crate::exec::{Immediate, Streams};
use crate::fetch::{Decode, Fetch};
use crate::ir::Statement;
use crate::observe::TransactionGuard;
use crate::pool::Pooled;
use crate::query::{Expect, Query};
use crate::row::RowCursor;
use crate::security::SecureTx;
use crate::sync::{Executor, Tx, TxConnection};
use crate::tx::TxOptions;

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

    /// [`cursor`](Self::cursor), for a result whose rows load `#[loaded]`
    /// fields with statements run beside it: outside a transaction, the
    /// cursor owns a read-only snapshot
    /// ([`TxAccess::Snapshot`](crate::ir::TxAccess::Snapshot)) that its
    /// statements share, opened before its statement and ended when it is
    /// dropped. Read-only, so ending it by rolling back loses nothing.
    ///
    /// The default opens no snapshot: right for a transaction, whose
    /// statements run in it. A connection overrides it with
    /// [`begin_snapshot`](crate::sync::begin_snapshot), kept by its
    /// cursor, and opens the cursor and runs the statements beside it
    /// [`within_snapshot`](crate::sync::within_snapshot); a pool opens it
    /// on the connection it checks out.
    fn snapshot_cursor<'c>(
        &'c self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<Self::Cursor<'c>, Self::Error> {
        self.cursor(statement, expect, batch)
    }
}

/// Opens a cursor on a portal, with a snapshot or without.
pub(crate) trait Open: Portal {
    /// Opens `parts`' cursor.
    fn open(&self, parts: Parts) -> Result<Self::Cursor<'_>, Self::Error> {
        let Parts {
            statement,
            expect,
            batch,
            snapshot,
        } = parts;

        match snapshot {
            true => self.snapshot_cursor(statement, expect, batch),
            false => self.cursor(statement, expect, batch),
        }
    }
}

impl<P: Portal + ?Sized> Open for P {}

/// Opens a read-only snapshot on `conn` for a cursor that loads
/// `#[loaded]` fields beside its rows
/// ([`Portal::snapshot_cursor`]): `None` inside a transaction, whose
/// statements need none. Keep it in the cursor, declared after what reads
/// the rows and holds the connection's
/// [`Reading`](crate::tx::Reading) guard, so it ends once they are
/// dropped.
pub fn begin_snapshot<C: TxConnection>(conn: &C) -> Result<Option<Tx<&C>>, C::Error> {
    if conn.slot().is_open() {
        return Ok(None);
    }

    Tx::begin(conn, TxOptions::default().snapshot()).map(Some)
}

/// Runs `run`, whose statements belong to the cursor's `snapshot`, if it
/// owns one ([`begin_snapshot`]): how a driver opens the cursor and runs
/// the statements beside its rows, so that both are reported inside the
/// snapshot's transaction.
pub fn within_snapshot<C: TxConnection, T>(
    snapshot: Option<&Tx<&C>>,
    run: impl FnOnce() -> T,
) -> T {
    TransactionGuard::within_any(snapshot.map(|tx| &tx.guarded().guard), run)
}

/// A sync streamed query: an `Iterator` of rows or batches, read through the
/// executor's [`Portal::cursor`]. What `query.execute(&tx)` returns for a
/// streamed query ([`Execute`](crate::exec::Execute)).
impl<E, R> Streams<E, R> for Immediate
where
    E: Portal + ?Sized,
    R: Iterator<Item: Fetch>,
{
    type Output<'e>
        = Decode<E::Cursor<'e>, R::Item, E::Error>
    where
        E: 'e;

    fn stream(engine: &E, query: Query<R>) -> Decode<E::Cursor<'_>, R::Item, E::Error> {
        let (parts, plan) = parts(query, Some(engine.dialect().id()));

        Decode::new(
            parts
                .map_err(E::Error::from)
                .and_then(|parts| engine.open(parts)),
            plan,
        )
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

    fn snapshot_cursor<'c>(
        &'c self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<T::Cursor<'c>, T::Error> {
        self.inner().snapshot_cursor(statement, expect, batch)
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

    fn snapshot_cursor<'c>(
        &'c self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<Self::Cursor<'c>, Self::Error> {
        (**self).snapshot_cursor(statement, expect, batch)
    }
}
