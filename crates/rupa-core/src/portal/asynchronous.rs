//! Streaming on an async executor: [`Portal`], and its forwarding through
//! [`SecureTx`] and [`Pooled`]; a transaction's is in [`tx`](super::tx).

use std::num::NonZeroUsize;
use std::ops::Deref;

use super::{Parts, parts};
use crate::asynchronous::{Executor, TxConnection};
use crate::dialect::Dialect;
use crate::exec::{Awaited, Streams};
use crate::fetch::{DecodeStream, Fetch, Stream};
use crate::ir::{Statement, TxStatement};
use crate::observe::{TransactionGuard, TransactionStep};
use crate::pool::Pooled;
use crate::query::{Expect, Query};
use crate::row::AsyncRowCursor;
use crate::security::SecureTx;
use crate::tx::TxOptions;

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

    /// [`cursor`](Self::cursor), for a result whose rows load `#[loaded]`
    /// fields with statements run beside it; see
    /// `sync::Portal::snapshot_cursor`. It does no I/O either: outside a
    /// transaction, the cursor claims the connection's transaction slot
    /// here ([`Snapshot::claim`]), sends the snapshot's `BEGIN` before its
    /// statement on the first poll, and its `COMMIT` when the stream ends
    /// it ([`AsyncRowCursor::poll_end`]). What it polls after the `BEGIN`
    /// it polls [`within_snapshot`].
    ///
    /// The default opens no snapshot: right for a transaction.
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

/// The read-only snapshot an async cursor owns while it loads `#[loaded]`
/// fields beside its rows ([`Portal::snapshot_cursor`]). The cursor holds
/// the connection's [`Reading`](crate::tx::Reading) guard, so it sends the
/// snapshot's statements itself, bypassing the busy check; this guard
/// keeps the connection's transaction slot meanwhile.
///
/// Dropped while the snapshot is open, it defers its rollback
/// ([`TxConnection::defer_rollback`]); while its `BEGIN` or `COMMIT` is in
/// flight, whether it is open is unknown, so it poisons the connection
/// ([`TxConnection::poison`]), as a cancelled transaction-control
/// statement does.
#[must_use = "dropping the snapshot releases the transaction slot"]
pub struct Snapshot<'c, C: TxConnection + ?Sized> {
    conn: &'c C,
    stage: Stage,
    /// Reports the snapshot's transaction once its `BEGIN` is sent.
    guard: TransactionGuard,
}

/// Where a [`Snapshot`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Claimed,
    Beginning,
    Open,
    Committing,
    Ended,
}

impl<'c, C: TxConnection + ?Sized> Snapshot<'c, C> {
    /// Claims `conn`'s transaction slot for a snapshot; `None` inside a
    /// transaction, whose statements need none. It sends nothing.
    pub fn claim(conn: &'c C) -> Result<Option<Self>, C::Error> {
        if conn.slot().is_open() {
            return Ok(None);
        }

        conn.slot().claim(0)?.keep();

        Ok(Some(Self {
            conn,
            stage: Stage::Claimed,
            guard: TransactionGuard::none(),
        }))
    }

    /// Whether the snapshot's `BEGIN` is still to be sent.
    pub fn is_claimed(&self) -> bool {
        self.stage == Stage::Claimed
    }

    /// The `BEGIN` to send before the cursor's statement; report its
    /// answer with [`answered`](Self::answered).
    pub fn begin(&mut self) -> TxStatement {
        self.stage = Stage::Beginning;
        self.guard = TransactionGuard::open(self.conn.dialect().id(), 0);

        TxStatement::Begin(TxOptions::default().snapshot())
    }

    /// The `COMMIT` that ends the snapshot; report its answer with
    /// [`answered`](Self::answered).
    pub fn commit(&mut self) -> TxStatement {
        self.stage = Stage::Committing;

        TxStatement::Commit
    }

    /// Records the answer to the `BEGIN` or `COMMIT` last sent: a failed
    /// `BEGIN` opened nothing, a failed `COMMIT` leaves the snapshot to roll
    /// back.
    ///
    /// The snapshot is reported as a transaction from its `BEGIN` on: as
    /// committed when its `COMMIT` succeeded, as failed when either did, and
    /// else as dropped.
    pub fn answered<T>(&mut self, answer: &Result<T, C::Error>) {
        self.stage = match (self.stage, answer) {
            (Stage::Beginning, Ok(_)) => Stage::Open,
            (Stage::Beginning, Err(e)) => {
                self.guard.failed(TransactionStep::Begin, e);

                Stage::Claimed
            }
            (Stage::Committing, Ok(_)) => {
                self.guard.committed();

                Stage::Ended
            }
            (Stage::Committing, Err(e)) => {
                self.guard.failed(TransactionStep::Commit, e);

                Stage::Open
            }
            (stage, _) => stage,
        };
    }

    /// The snapshot's transaction, for what is reported inside it; `None`
    /// until its `BEGIN` succeeded. What a driver sends before that `BEGIN`,
    /// such as a lock release the connection owes, is not part of it.
    fn transaction(&self) -> Option<&TransactionGuard> {
        match self.stage {
            Stage::Claimed | Stage::Beginning => None,
            Stage::Open | Stage::Committing | Stage::Ended => Some(&self.guard),
        }
    }

    /// Whether the snapshot is open and must be committed.
    pub fn is_open(&self) -> bool {
        self.stage == Stage::Open
    }
}

/// Runs `run`, whose statements belong to the cursor's `snapshot`, if it
/// owns one: how a driver polls the cursor's rows and the statements beside
/// them, so that they are reported inside the snapshot's transaction. Until
/// its `BEGIN` succeeded nothing is: what `run` sends then comes before it.
pub fn within_snapshot<C: TxConnection + ?Sized, T>(
    snapshot: Option<&Snapshot<'_, C>>,
    run: impl FnOnce() -> T,
) -> T {
    TransactionGuard::within_any(snapshot.and_then(Snapshot::transaction), run)
}

impl<C: TxConnection + ?Sized> Drop for Snapshot<'_, C> {
    fn drop(&mut self) {
        match self.stage {
            Stage::Claimed | Stage::Ended => {}
            Stage::Open => self.conn.defer_rollback(0),
            Stage::Beginning | Stage::Committing => self.conn.poison(),
        }

        self.conn.slot().release(0);
    }
}

impl<C: TxConnection + ?Sized> std::fmt::Debug for Snapshot<'_, C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Snapshot")
            .field("stage", &self.stage)
            .finish_non_exhaustive()
    }
}

/// An async streamed query: a `Stream` of rows or batches, read through the
/// executor's [`Portal::cursor`]. What `query.execute(&tx)` returns for a
/// streamed query ([`Execute`](crate::exec::Execute)), with no `.await`:
/// the statement is sent on its first poll. The stream is `Send` and
/// `Unpin`, so `StreamExt::next` works on it without pinning.
impl<E, R> Streams<E, R> for Awaited
where
    E: Portal + ?Sized,
    R: Stream<Item: Fetch>,
{
    type Output<'e>
        = DecodeStream<E::Cursor<'e>, R::Item, E::Error>
    where
        E: 'e;

    fn stream(engine: &E, query: Query<R>) -> DecodeStream<E::Cursor<'_>, R::Item, E::Error> {
        let (parts, plan) = parts(query, Some(engine.dialect().id()));

        DecodeStream::new(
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

    fn snapshot_cursor<'c>(
        &'c self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<Self::Cursor<'c>, Self::Error> {
        (**self).snapshot_cursor(statement, expect, batch)
    }
}

#[cfg(test)]
mod tests;
