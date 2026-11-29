//! Advisory locks on async transactions and connections, with the same
//! names as the [`sync`](super::sync) mode.

use std::future::Future;
use std::ops::Deref;
use std::time::Duration;

use super::{Locked, acquire_statement, acquired, answer, check, released, timeout_fits};
use crate::error::TxError;
use crate::exec::{AsyncExecutor, ExecError};
use crate::ir::{LockScope, LockStatement, LockWait, Statement};
use crate::lock::LockKey;
use crate::query::Expect;
use crate::tx::{AsyncTransaction, AsyncTransactional, AsyncTxConnection};

/// Runs `statement` on `executor` and returns its answer.
async fn run<E: AsyncExecutor<Error: From<TxError>> + ?Sized>(
    executor: &E,
    statement: LockStatement,
) -> Result<Option<bool>, E::Error> {
    check(executor.dialect())?;

    let outcome = executor
        .execute(&Statement::Lock(statement), Expect::Exists)
        .await?;

    Ok(answer(outcome)?)
}

/// Takes `key` on `executor` for `scope`; `false` if `wait` is
/// [`LockWait::Try`] and another session holds it.
async fn acquire<E: AsyncExecutor<Error: From<TxError>> + ?Sized>(
    executor: &E,
    key: LockKey,
    scope: LockScope,
    wait: LockWait,
) -> Result<bool, E::Error> {
    let answer = run(executor, acquire_statement(key, scope, wait)?).await?;

    Ok(acquired(key, wait, answer)?)
}

/// Transaction-scoped advisory locks, on every async transaction (and
/// savepoint); see [`sync::Locking`](super::sync::Locking).
///
/// A transaction-scoped acquisition cancelled in flight needs no repair on
/// PostgreSQL, whose server ends the lock with the transaction. Where
/// transaction scope is emulated with session locks (MySQL, memory) it
/// poisons the connection, as a session acquisition does (see the
/// [module docs](super)).
pub trait Locking: AsyncTransaction<Error: From<TxError>> {
    /// Takes `key`, waiting while another session holds it.
    fn lock(&self, key: LockKey) -> impl Future<Output = Result<Locked, Self::Error>> + Send {
        async move {
            acquire(self, key, LockScope::Transaction, LockWait::Block).await?;

            Ok(Locked { key })
        }
    }

    /// Takes `key` if no other session holds it; `None` if one does.
    fn try_lock(
        &self,
        key: LockKey,
    ) -> impl Future<Output = Result<Option<Locked>, Self::Error>> + Send {
        async move {
            let taken = acquire(self, key, LockScope::Transaction, LockWait::Try).await?;

            Ok(taken.then_some(Locked { key }))
        }
    }

    /// Takes `key`, waiting at most `timeout`; see
    /// [`sync::Locking::lock_with_timeout`](super::sync::Locking::lock_with_timeout).
    fn lock_with_timeout<'t>(
        &'t self,
        key: LockKey,
        timeout: Duration,
    ) -> impl Future<Output = Result<Locked, Self::Error>> + Send + 't
    where
        Self: AsyncTransactional,
    {
        async move {
            // Refused before a savepoint is opened for it.
            timeout_fits(key, timeout)?;

            let savepoint = self.begin().await?;
            let wait = LockWait::Timeout(timeout);

            match acquire(&savepoint, key, LockScope::Transaction, wait).await {
                Ok(_) => {
                    savepoint.commit().await?;

                    Ok(Locked { key })
                }
                Err(e) => {
                    savepoint.rollback().await?;

                    Err(e)
                }
            }
        }
    }
}

impl<T: AsyncTransaction<Error: From<TxError>>> Locking for T {}

/// Session-scoped advisory locks, on every async connection; see
/// [`sync::SessionLocking`](super::sync::SessionLocking).
pub trait SessionLocking: AsyncTxConnection {
    /// Takes `key`, waiting while another session holds it.
    fn lock_session(
        &self,
        key: LockKey,
    ) -> impl Future<Output = Result<SessionLock<&Self>, Self::Error>> + Send {
        SessionLock::acquire(self, key)
    }

    /// Takes `key` if no other session holds it; `None` if one does.
    fn try_lock_session(
        &self,
        key: LockKey,
    ) -> impl Future<Output = Result<Option<SessionLock<&Self>>, Self::Error>> + Send {
        SessionLock::try_acquire(self, key)
    }

    /// Takes `key`, waiting at most `timeout`; see
    /// [`sync::SessionLocking::lock_session_with_timeout`](super::sync::SessionLocking::lock_session_with_timeout).
    fn lock_session_with_timeout(
        &self,
        key: LockKey,
        timeout: Duration,
    ) -> impl Future<Output = Result<SessionLock<&Self>, Self::Error>> + Send {
        SessionLock::acquire_with_timeout(self, key, timeout)
    }
}

impl<C: AsyncTxConnection + ?Sized> SessionLocking for C {}

type Conn<C> = <C as Deref>::Target;
type ConnErr<C> = <Conn<C> as AsyncExecutor>::Error;

/// A session-scoped advisory lock on the async connection `C` holds; see
/// [`sync::SessionLock`](super::sync::SessionLock).
///
/// `Drop` cannot await: a guard dropped while held defers the release to
/// the connection ([`AsyncTxConnection::defer_unlock`]), which sends it
/// before its next statement. Prefer [`unlock`](Self::unlock). An `unlock`
/// cancelled in flight [poisons](AsyncTxConnection::poison) the connection.
#[must_use = "the lock is released when the guard is dropped"]
#[derive(Debug)]
pub struct SessionLock<C>
where
    C: Deref<Target: AsyncTxConnection>,
{
    conn: C,
    key: LockKey,
    state: Hold,
}

/// Where a [`SessionLock`] stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hold {
    /// Held; a drop defers the release.
    Held,
    /// The release was sent and not yet answered; a drop poisons.
    Releasing,
    /// Released, or the release lost its answer and poisoned the
    /// connection.
    Done,
}

/// Poisons the connection if a lock operation does not finish, unless
/// [`finish`](Self::finish)ed: a cancelled acquisition or release may or may
/// not have happened.
struct InFlight<'c, C: AsyncTxConnection + ?Sized> {
    conn: &'c C,
    finished: bool,
}

impl<'c, C: AsyncTxConnection + ?Sized> InFlight<'c, C> {
    fn new(conn: &'c C) -> Self {
        Self {
            conn,
            finished: false,
        }
    }

    fn finish(mut self) {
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

impl<C> SessionLock<C>
where
    C: Deref<Target: AsyncTxConnection> + Send + Sync,
{
    /// Takes `key` on `conn`, waiting while another session holds it.
    pub async fn acquire(conn: C, key: LockKey) -> Result<Self, ConnErr<C>> {
        Self::take(conn, key, LockWait::Block)
            .await
            .map(|guard| guard.expect("a blocking acquisition either takes the lock or fails"))
    }

    /// Takes `key` on `conn`, waiting at most `timeout`;
    /// [`TxError::LockTimeout`] if another session still holds it then.
    pub async fn acquire_with_timeout(
        conn: C,
        key: LockKey,
        timeout: Duration,
    ) -> Result<Self, ConnErr<C>> {
        Self::take(conn, key, LockWait::Timeout(timeout))
            .await
            .map(|guard| guard.expect("a timed acquisition either takes the lock or fails"))
    }

    /// Takes `key` on `conn` if no other session holds it; `None` if one
    /// does.
    pub async fn try_acquire(conn: C, key: LockKey) -> Result<Option<Self>, ConnErr<C>> {
        Self::take(conn, key, LockWait::Try).await
    }

    async fn take(conn: C, key: LockKey, wait: LockWait) -> Result<Option<Self>, ConnErr<C>> {
        let in_flight = InFlight::new(&*conn);
        let taken = acquire(&*conn, key, LockScope::Session, wait).await;

        // A lost answer leaves the lock's state unknown: the drop poisons.
        if taken.as_ref().is_err_and(ExecError::outcome_unknown) {
            drop(in_flight);
        } else {
            in_flight.finish();
        }

        Ok(taken?.then(|| Self {
            conn,
            key,
            state: Hold::Held,
        }))
    }

    /// The lock that is held.
    pub fn key(&self) -> LockKey {
        self.key
    }

    /// The connection holding the lock.
    pub fn connection(&self) -> &Conn<C> {
        &self.conn
    }

    /// Releases the lock now; see
    /// [`sync::SessionLock::unlock`](super::sync::SessionLock::unlock).
    pub async fn unlock(mut self) -> Result<(), ConnErr<C>> {
        self.state = Hold::Releasing;

        let answer = run(&*self.conn, LockStatement::release(self.key)).await;

        self.state = match &answer {
            // Refused by the database: still held, so the drop defers it.
            Err(e) if !e.outcome_unknown() => Hold::Held,
            Err(_) => {
                self.conn.poison();

                Hold::Done
            }
            Ok(_) => Hold::Done,
        };

        Ok(released(self.key, answer?)?)
    }
}

impl<C> Drop for SessionLock<C>
where
    C: Deref<Target: AsyncTxConnection>,
{
    fn drop(&mut self) {
        match self.state {
            Hold::Held => self.conn.defer_unlock(self.key),
            Hold::Releasing => self.conn.poison(),
            Hold::Done => {}
        }
    }
}
