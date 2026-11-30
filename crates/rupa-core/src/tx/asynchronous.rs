//! Async transactions: the async counterparts of the traits and the guard
//! in the parent module.

use std::future::Future;
use std::ops::Deref;

use super::{TxConn, TxOptions, TxSlot, finish_statement, open_statement};
use crate::error::TxError;
use crate::exec::{AsyncExecutor, Awaited, Engine, Outcome};
use crate::ir::{Statement, TxStatement};
use crate::lock::LockKey;
use crate::query::Expect;

/// An open async transaction.
pub trait AsyncTransaction: AsyncExecutor + Sized {
    /// Commits the transaction (or releases the savepoint).
    fn commit(self) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// Rolls the transaction (or savepoint) back.
    fn rollback(self) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

/// An async executor that can open transactions: a connection, a pool or a
/// transaction (whose transactions are savepoints).
pub trait AsyncTransactional: AsyncExecutor {
    /// The transaction type.
    type Tx<'t>: AsyncTransaction
        + AsyncTransactional
        + Send
        + Sync
        + AsyncExecutor<Dialect = Self::Dialect, Error = Self::Error>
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

/// Async counterpart of [`TxConnection`](crate::tx::TxConnection). Implementing it makes the connection
/// [`AsyncTransactional`], with [`AsyncTx`] as its transaction.
///
/// Dropping an [`AsyncTx`] calls [`defer_rollback`](Self::defer_rollback),
/// which cannot await: the rollback is sent before the next statement, or by
/// [`clean`](Self::clean) when a pool takes the connection back.
pub trait AsyncTxConnection: AsyncExecutor<Error: From<TxError>> {
    /// Runs a transaction-control statement now (after any deferred rollback).
    fn control(
        &self,
        statement: TxStatement,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;

    /// Records a rollback to `depth` (`0` = the whole transaction) that must
    /// be sent before the next statement.
    fn defer_rollback(&self, depth: u32);

    /// Records the release of the session lock `key` that must be sent
    /// before the next statement; see
    /// [`TxConnection::defer_unlock`](crate::tx::TxConnection::defer_unlock).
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
    /// [`TxConnection::slot`](crate::tx::TxConnection::slot).
    fn slot(&self) -> &TxSlot;
}

/// An open async transaction (`depth == 0`) or savepoint (`depth > 0`) on
/// the connection `C` holds; see [`Tx`](crate::tx::Tx).
///
/// Dropped without `commit` or `rollback`, it defers the rollback to the
/// connection (see the [module docs](crate::tx)).
pub struct AsyncTx<C>
where
    C: Deref<Target: AsyncTxConnection>,
{
    conn: C,
    depth: u32,
    /// Set only once `COMMIT`/`ROLLBACK` succeeded, so a cancelled or failed
    /// finish still leaves the rollback to `Drop`.
    done: bool,
}

type AsyncErr<C> = <TxConn<C> as AsyncExecutor>::Error;

impl<C> AsyncTx<C>
where
    C: Deref<Target: AsyncTxConnection> + Send + Sync,
{
    /// Opens a top-level transaction on `conn`.
    pub async fn begin(conn: C, options: TxOptions) -> Result<Self, AsyncErr<C>> {
        Self::open(conn, 0, options).await
    }

    async fn open(conn: C, depth: u32, options: TxOptions) -> Result<Self, AsyncErr<C>> {
        let statement = open_statement(depth, options)?;
        let claim = conn.slot().claim(depth)?;

        control(&*conn, statement).await?;
        claim.keep();

        Ok(Self {
            conn,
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
        &self.conn
    }

    async fn finish(mut self, commit: bool) -> Result<(), AsyncErr<C>> {
        control(&*self.conn, finish_statement(commit, self.depth)).await?;
        self.done = true;
        Ok(())
    }
}

/// Runs `statement` on `conn`, poisoning `conn` if the future is dropped
/// before the answer arrives: the statement may or may not have run, so the
/// session's transaction state is unknown (see the
/// [module docs](crate::tx#cancelling-a-transaction-control-statement)).
async fn control<C: AsyncTxConnection + ?Sized>(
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
pub(crate) struct InFlight<'c, C: AsyncTxConnection + ?Sized> {
    conn: &'c C,
    finished: bool,
}

impl<'c, C: AsyncTxConnection + ?Sized> InFlight<'c, C> {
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

impl<C: AsyncTxConnection + ?Sized> Drop for InFlight<'_, C> {
    fn drop(&mut self) {
        if !self.finished {
            self.conn.poison();
        }
    }
}

impl<C> Drop for AsyncTx<C>
where
    C: Deref<Target: AsyncTxConnection>,
{
    fn drop(&mut self) {
        if !self.done {
            self.conn.defer_rollback(self.depth);
        }

        self.conn.slot().release(self.depth);
    }
}

impl<C> Engine for AsyncTx<C>
where
    C: Deref<Target: AsyncTxConnection> + Send + Sync,
{
    type Completion = Awaited;
}

impl<C> AsyncExecutor for AsyncTx<C>
where
    C: Deref<Target: AsyncTxConnection> + Send + Sync,
{
    type Dialect = <TxConn<C> as AsyncExecutor>::Dialect;
    type Error = AsyncErr<C>;

    fn dialect(&self) -> &Self::Dialect {
        self.conn.dialect()
    }

    fn execute(
        &self,
        statement: &Statement,
        expect: Expect,
    ) -> impl Future<Output = Result<Outcome, Self::Error>> + Send {
        self.conn.execute(statement, expect)
    }
}

impl<C> AsyncTransaction for AsyncTx<C>
where
    C: Deref<Target: AsyncTxConnection> + Send + Sync,
{
    fn commit(self) -> impl Future<Output = Result<(), Self::Error>> + Send {
        self.finish(true)
    }

    fn rollback(self) -> impl Future<Output = Result<(), Self::Error>> + Send {
        self.finish(false)
    }
}

impl<C> AsyncTransactional for AsyncTx<C>
where
    C: Deref<Target: AsyncTxConnection + Sync> + Send + Sync,
{
    type Tx<'s>
        = AsyncTx<&'s TxConn<C>>
    where
        Self: 's;

    fn begin_with(
        &self,
        options: TxOptions,
    ) -> impl Future<Output = Result<Self::Tx<'_>, Self::Error>> + Send {
        AsyncTx::open(&*self.conn, self.depth + 1, options)
    }
}
