//! Asynchronous transactions: the traits and the [`Tx`] guard, with the
//! same names as the sync mode's.

use std::future::Future;
use std::ops::Deref;

use super::{Finish, TxConn, TxOptions, TxSlot, finish_statement, open_statement};
use crate::asynchronous::Executor;
use crate::connection::DynPortal;
use crate::dialect::Dialect;
use crate::error::TxError;
use crate::exec::{Awaited, Engine, Outcome};
use crate::ir::{Statement, TxStatement};
use crate::lock::LockKey;
use crate::observe::{TransactionGuard, TransactionStep};
use crate::portal::tx::Guarded;
use crate::prepared::Bound;
use crate::query::{Expect, Query, QueryResult};

/// An open async transaction.
pub trait Transaction: Executor + Sized {
    /// Commits the transaction (or releases the savepoint).
    fn commit(self) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// Rolls the transaction (or savepoint) back.
    fn rollback(self) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

/// An async executor that can open transactions: a connection, a pool or a
/// transaction (whose transactions are savepoints).
pub trait Transactional: Executor {
    /// The transaction type.
    type Tx<'t>: Transaction
        + Transactional
        + Send
        + Sync
        + Executor<Dialect = Self::Dialect, Error = Self::Error>
        + 't
    where
        Self: 't;

    /// Starts a transaction with `options`. On a transaction, options must be
    /// the default (savepoints have none); anything else is an error.
    fn begin_with(
        &self,
        options: TxOptions,
    ) -> impl Future<Output = Result<Self::Tx<'_>, Self::Error>> + Send;

    /// Starts a transaction with default options.
    fn begin(&self) -> impl Future<Output = Result<Self::Tx<'_>, Self::Error>> + Send {
        self.begin_with(TxOptions::default())
    }

    /// Runs `f` in a transaction: commits if it returns `Ok`, rolls back if it
    /// returns `Err`.
    ///
    /// The returned future is `Send` whenever `f`'s future is; with a concrete
    /// executor type the compiler sees that. Generic code that must spawn the
    /// future can use the guard API (`begin` / `commit`) instead.
    fn transaction<'a, T, E, F>(&'a self, f: F) -> impl Future<Output = Result<T, E>>
    where
        F: AsyncFnOnce(&Self::Tx<'a>) -> Result<T, E>,
        E: From<Self::Error>,
    {
        async move {
            let tx = self.begin().await?;
            match f(&tx).await {
                Ok(value) => {
                    tx.commit().await?;
                    Ok(value)
                }
                Err(e) => {
                    let _ = tx.rollback().await;
                    Err(e)
                }
            }
        }
    }
}

/// An async connection that can run transaction-control statements; the
/// async counterpart of `sync::TxConnection`. Implementing it makes the
/// connection [`Transactional`], with [`Tx`] as its transaction.
///
/// Dropping a [`Tx`] calls [`defer_rollback`](Self::defer_rollback),
/// which cannot await: the rollback is sent before the next statement, or by
/// [`clean`](Self::clean) when a pool takes the connection back.
pub trait TxConnection: Executor<Error: From<TxError>> {
    /// Runs a transaction-control statement now (after any deferred rollback).
    fn control(
        &self,
        statement: TxStatement,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;

    /// Records a rollback to `depth` (`0` = the whole transaction) that must
    /// be sent before the next statement.
    fn defer_rollback(&self, depth: u32);

    /// Records the release of the session lock `key` that must be sent
    /// before the next statement; see `sync::TxConnection::defer_unlock`.
    /// Dropping an async [`SessionLock`](crate::lock::asynchronous::SessionLock)
    /// calls it.
    fn defer_unlock(&self, key: LockKey);

    /// Marks the connection unusable: an advisory-lock acquisition or
    /// release was interrupted, so the session's lock holds are unknown
    /// (they are counted, so neither releasing nor keeping is safe), or a
    /// transaction-control statement was, so whether a transaction or
    /// savepoint is open is unknown (see the
    /// [module docs](crate::tx#cancelling-a-transaction-control-statement)). From
    /// now on every statement, and `clean`, fails with
    /// [`TxError::Poisoned`](crate::error::TxError::Poisoned), and pools
    /// discard the connection.
    fn poison(&self);

    /// Whether a deferred rollback or lock release has not been sent yet.
    fn is_dirty(&self) -> bool;

    /// Whether the connection owes an advisory-lock release, owes the
    /// rollback of a transaction that holds advisory locks, or is poisoned,
    /// so it must not sit idle in a pool: it would keep holding the lock
    /// until its next checkout. A pool closes such a connection instead of
    /// returning it, always; one that owes only the rollback of a
    /// transaction without locks is closed too, except by a pool whose only
    /// connection is the database (in-memory SQLite), which keeps it and
    /// rolls back on the next checkout. Drivers answer it with
    /// [`LockState::owes_release`](crate::lock::LockState::owes_release).
    ///
    /// Defaults to [`is_dirty`](Self::is_dirty), the cautious answer.
    fn owes_lock_release(&self) -> bool {
        self.is_dirty()
    }

    /// Whether the session carries state no other user of a pool may
    /// inherit, such as a migration run's settings and locks, so a pool
    /// closes the connection when it is returned instead of keeping it idle.
    ///
    /// Defaults to `false`: a connection without such state.
    fn holds_session_state(&self) -> bool {
        false
    }

    /// Sends the deferred rollback and lock releases, if any. Pools call
    /// this before reusing a connection.
    fn clean(&self) -> impl Future<Output = Result<(), Self::Error>> + Send;

    /// The connection's top-level transaction slot; see
    /// `sync::TxConnection::slot`.
    fn slot(&self) -> &TxSlot;
}

/// An open async transaction (`depth == 0`) or savepoint (`depth > 0`) on
/// the connection `C` holds; see `sync::Tx`.
///
/// Dropped without `commit` or `rollback`, it defers the rollback to the
/// connection (see the [module docs](crate::tx)).
pub struct Tx<C>
where
    C: Deref<Target: TxConnection>,
{
    /// The connection, and the guard its statements run in.
    on: Guarded<C>,
    depth: u32,
    /// Set only once `COMMIT`/`ROLLBACK` succeeded, so a cancelled or failed
    /// finish still leaves the rollback to `Drop`.
    done: bool,
}

type AsyncErr<C> = <TxConn<C> as Executor>::Error;

impl<C> Tx<C>
where
    C: Deref<Target: TxConnection> + Send + Sync,
{
    /// Opens a top-level transaction on `conn`.
    pub async fn begin(conn: C, options: TxOptions) -> Result<Self, AsyncErr<C>> {
        Self::open(conn, 0, options).await
    }

    async fn open(conn: C, depth: u32, options: TxOptions) -> Result<Self, AsyncErr<C>> {
        let statement = open_statement(depth, options)?;
        let claim = conn.slot().claim(depth)?;
        let mut guard = TransactionGuard::open(conn.dialect().id(), depth);

        if let Err(e) = control(&*conn, statement).await {
            guard.failed(TransactionStep::Begin, &e);

            return Err(e);
        }

        claim.keep();

        Ok(Self {
            on: Guarded { conn, guard },
            depth,
            done: false,
        })
    }

    /// `0` for a transaction, `n` for the `n`th nested savepoint.
    pub fn depth(&self) -> u32 {
        self.depth
    }

    /// The connection the transaction runs on. Statements sent through the
    /// driver's own API bypass the transaction guard; use with care.
    pub fn connection(&self) -> &TxConn<C> {
        &self.on.conn
    }

    /// The connection with the guard its statements run in.
    pub(crate) fn guarded(&self) -> &Guarded<C> {
        &self.on
    }

    async fn finish(mut self, finish: Finish) -> Result<(), AsyncErr<C>> {
        let statement = finish_statement(finish, self.depth);

        let sent = control(&*self.on.conn, statement);

        if let Err(e) = self.on.guard.awaited(sent).await {
            self.on.guard.failed(finish.into(), &e);

            return Err(e);
        }

        self.done = true;

        match finish {
            Finish::Commit => self.on.guard.committed(),
            Finish::Rollback => self.on.guard.rolled_back(),
        }

        Ok(())
    }
}

/// Runs `statement` on `conn`, poisoning `conn` if the future is dropped
/// before the answer arrives: the statement may or may not have run, so the
/// session's transaction state is unknown (see the
/// [module docs](crate::tx#cancelling-a-transaction-control-statement)).
async fn control<C: TxConnection + ?Sized>(
    conn: &C,
    statement: TxStatement,
) -> Result<(), C::Error> {
    let in_flight = InFlight::new(conn);
    let result = conn.control(statement).await;

    in_flight.finish();

    result
}

/// Poisons the connection if a statement whose outcome must be known does
/// not finish, unless [`finish`](Self::finish)ed: a cancelled
/// transaction-control statement, advisory-lock acquisition or release may
/// or may not have run.
pub(crate) struct InFlight<'c, C: TxConnection + ?Sized> {
    conn: &'c C,
    finished: bool,
}

impl<'c, C: TxConnection + ?Sized> InFlight<'c, C> {
    pub(crate) fn new(conn: &'c C) -> Self {
        Self {
            conn,
            finished: false,
        }
    }

    pub(crate) fn finish(mut self) {
        self.finished = true;
    }
}

impl<C: TxConnection + ?Sized> Drop for InFlight<'_, C> {
    fn drop(&mut self) {
        if !self.finished {
            self.conn.poison();
        }
    }
}

impl<C> Drop for Tx<C>
where
    C: Deref<Target: TxConnection>,
{
    fn drop(&mut self) {
        if !self.done {
            self.on.conn.defer_rollback(self.depth);
        }

        self.on.conn.slot().release(self.depth);
    }
}

impl<C> Engine for Tx<C>
where
    C: Deref<Target: TxConnection> + Send + Sync,
{
    type Mode = Awaited;
}

impl<C> Executor for Tx<C>
where
    C: Deref<Target: TxConnection> + Send + Sync,
{
    type Dialect = <TxConn<C> as Executor>::Dialect;
    type Error = AsyncErr<C>;

    fn dialect(&self) -> &Self::Dialect {
        self.on.conn.dialect()
    }

    fn execute(
        &self,
        statement: &Statement,
        expect: Expect,
    ) -> impl Future<Output = Result<Outcome, Self::Error>> + Send {
        self.on
            .guard
            .awaited(self.on.conn.execute(statement, expect))
    }

    fn execute_bound(
        &self,
        bound: Bound<'_>,
        expect: Expect,
    ) -> impl Future<Output = Result<Outcome, Self::Error>> + Send {
        self.on
            .guard
            .awaited(self.on.conn.execute_bound(bound, expect))
    }

    fn run<R: QueryResult + Send>(
        &self,
        query: Query<R>,
    ) -> impl Future<Output = Result<R, Self::Error>> + Send {
        self.on.guard.awaited(self.on.conn.run(query))
    }

    fn portal(&self) -> Option<&dyn DynPortal<Awaited>> {
        self.on.async_portal()
    }
}

impl<C> Transaction for Tx<C>
where
    C: Deref<Target: TxConnection> + Send + Sync,
{
    fn commit(self) -> impl Future<Output = Result<(), Self::Error>> + Send {
        self.finish(Finish::Commit)
    }

    fn rollback(self) -> impl Future<Output = Result<(), Self::Error>> + Send {
        self.finish(Finish::Rollback)
    }
}

impl<C> Transactional for Tx<C>
where
    C: Deref<Target: TxConnection + Sync> + Send + Sync,
{
    type Tx<'s>
        = Tx<&'s TxConn<C>>
    where
        Self: 's;

    fn begin_with(
        &self,
        options: TxOptions,
    ) -> impl Future<Output = Result<Self::Tx<'_>, Self::Error>> + Send {
        self.on
            .guard
            .awaited(Tx::open(&*self.on.conn, self.depth + 1, options))
    }
}

#[cfg(test)]
mod tests;
