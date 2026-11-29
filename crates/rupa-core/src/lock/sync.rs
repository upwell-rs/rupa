//! Advisory locks on sync transactions and connections. The async mode,
//! [`asynchronous`](super::asynchronous), has the same names.

use std::ops::Deref;
use std::time::Duration;

use super::{Locked, acquire_statement, acquired, answer, check, released, timeout_fits};
use crate::error::TxError;
use crate::exec::{ExecError, Executor};
use crate::ir::{LockScope, LockStatement, LockWait, Statement};
use crate::lock::LockKey;
use crate::query::Expect;
use crate::tx::{Transaction, Transactional, TxConnection};

/// Runs `statement` on `executor` and returns its answer.
fn run<E: Executor<Error: From<TxError>> + ?Sized>(
    executor: &E,
    statement: LockStatement,
) -> Result<Option<bool>, E::Error> {
    check(executor.dialect())?;

    let outcome = executor.execute(&Statement::Lock(statement), Expect::Exists)?;

    Ok(answer(outcome)?)
}

/// Takes `key` on `executor` for `scope`; `false` if `wait` is
/// [`LockWait::Try`] and another session holds it.
fn acquire<E: Executor<Error: From<TxError>> + ?Sized>(
    executor: &E,
    key: LockKey,
    scope: LockScope,
    wait: LockWait,
) -> Result<bool, E::Error> {
    let answer = run(executor, acquire_statement(key, scope, wait)?)?;

    Ok(acquired(key, wait, answer)?)
}

/// Transaction-scoped advisory locks, on every transaction (and savepoint).
///
/// A lock is held until the transaction ends, by commit, rollback or drop,
/// or until the savepoint it was taken in is rolled back. Holding it again in
/// the same transaction succeeds at once. See the [module docs](super) for
/// how each engine implements it.
pub trait Locking: Transaction<Error: From<TxError>> {
    /// Takes `key`, waiting while another session holds it.
    fn lock(&self, key: LockKey) -> Result<Locked, Self::Error> {
        acquire(self, key, LockScope::Transaction, LockWait::Block)?;

        Ok(Locked { key })
    }

    /// Takes `key` if no other session holds it; `None` if one does.
    fn try_lock(&self, key: LockKey) -> Result<Option<Locked>, Self::Error> {
        let taken = acquire(self, key, LockScope::Transaction, LockWait::Try)?;

        Ok(taken.then_some(Locked { key }))
    }

    /// Takes `key`, waiting at most `timeout` while another session holds
    /// it; [`TxError::LockTimeout`] if it is still held then. The wait runs
    /// in a savepoint, rolled back on timeout, so the transaction stays
    /// usable on every engine (a PostgreSQL error would abort it).
    fn lock_with_timeout(&self, key: LockKey, timeout: Duration) -> Result<Locked, Self::Error>
    where
        Self: Transactional,
    {
        // Refused before a savepoint is opened for it.
        timeout_fits(key, timeout)?;

        let savepoint = self.begin()?;
        let wait = LockWait::Timeout(timeout);

        match acquire(&savepoint, key, LockScope::Transaction, wait) {
            Ok(_) => {
                savepoint.commit()?;

                Ok(Locked { key })
            }
            Err(e) => {
                savepoint.rollback()?;

                Err(e)
            }
        }
    }
}

impl<T: Transaction<Error: From<TxError>>> Locking for T {}

/// Session-scoped advisory locks, on every connection.
///
/// The guard holds the lock across transactions, until it is unlocked or
/// dropped (or the connection closes). Take session locks on a single
/// connection, never on a pool, whose next statement may run elsewhere.
pub trait SessionLocking: TxConnection {
    /// Takes `key`, waiting while another session holds it.
    fn lock_session(&self, key: LockKey) -> Result<SessionLock<&Self>, Self::Error> {
        SessionLock::acquire(self, key)
    }

    /// Takes `key` if no other session holds it; `None` if one does.
    fn try_lock_session(&self, key: LockKey) -> Result<Option<SessionLock<&Self>>, Self::Error> {
        SessionLock::try_acquire(self, key)
    }

    /// Takes `key`, waiting at most `timeout`; [`TxError::LockTimeout`] if
    /// another session still holds it then. On PostgreSQL, a timeout inside
    /// an open transaction aborts that transaction (see the
    /// [module docs](super)).
    fn lock_session_with_timeout(
        &self,
        key: LockKey,
        timeout: Duration,
    ) -> Result<SessionLock<&Self>, Self::Error> {
        SessionLock::acquire_with_timeout(self, key, timeout)
    }
}

impl<C: TxConnection + ?Sized> SessionLocking for C {}

type Conn<C> = <C as Deref>::Target;
type ConnErr<C> = <Conn<C> as Executor>::Error;

/// A session-scoped advisory lock on the connection `C` holds: `&Conn` when
/// borrowed, or an owning handle (a `Box`, a pooled connection).
///
/// Released when dropped. A release the database refused is deferred to the
/// connection ([`TxConnection::defer_unlock`]); one whose answer was lost
/// has an unknown outcome, so it [poisons](TxConnection::poison) the
/// connection instead of being retried.
#[must_use = "the lock is released when the guard is dropped"]
#[derive(Debug)]
pub struct SessionLock<C>
where
    C: Deref<Target: TxConnection>,
{
    conn: C,
    key: LockKey,
    held: bool,
}

/// Poisons `conn` if `error` lost the answer to a session-lock statement,
/// so whether the session holds the lock is unknown.
fn poison_if_unknown<C: TxConnection + ?Sized>(conn: &C, error: &C::Error) {
    if error.outcome_unknown() {
        conn.poison();
    }
}

impl<C> SessionLock<C>
where
    C: Deref<Target: TxConnection>,
{
    /// Takes `key` on `conn`, waiting while another session holds it.
    pub fn acquire(conn: C, key: LockKey) -> Result<Self, ConnErr<C>> {
        Self::take(conn, key, LockWait::Block)
            .map(|guard| guard.expect("a blocking acquisition either takes the lock or fails"))
    }

    /// Takes `key` for `wait`; poisons `conn` if the answer was lost.
    fn take(conn: C, key: LockKey, wait: LockWait) -> Result<Option<Self>, ConnErr<C>> {
        let taken = acquire(&*conn, key, LockScope::Session, wait)
            .inspect_err(|e| poison_if_unknown(&*conn, e))?;

        Ok(taken.then(|| Self {
            conn,
            key,
            held: true,
        }))
    }

    /// Takes `key` on `conn`, waiting at most `timeout`;
    /// [`TxError::LockTimeout`] if another session still holds it then.
    pub fn acquire_with_timeout(
        conn: C,
        key: LockKey,
        timeout: Duration,
    ) -> Result<Self, ConnErr<C>> {
        Self::take(conn, key, LockWait::Timeout(timeout))
            .map(|guard| guard.expect("a timed acquisition either takes the lock or fails"))
    }

    /// Takes `key` on `conn` if no other session holds it; `None` if one
    /// does.
    pub fn try_acquire(conn: C, key: LockKey) -> Result<Option<Self>, ConnErr<C>> {
        Self::take(conn, key, LockWait::Try)
    }

    /// The lock that is held.
    pub fn key(&self) -> LockKey {
        self.key
    }

    /// The connection holding the lock.
    pub fn connection(&self) -> &Conn<C> {
        &self.conn
    }

    /// Releases the lock now. Fails with [`TxError::LockNotHeld`] if the
    /// session no longer held it (it was released through the driver's own
    /// API). A release the database refused (in an aborted PostgreSQL
    /// transaction, say) is deferred to the connection, which sends it
    /// after the rollback; one whose answer was lost poisons the connection.
    pub fn unlock(mut self) -> Result<(), ConnErr<C>> {
        self.held = false;

        let answer = run(&*self.conn, LockStatement::release(self.key))
            .inspect_err(|e| self.release_failed(e))?;

        Ok(released(self.key, answer)?)
    }

    /// A release failed: the lock is still held if the database refused it,
    /// unknown if the answer was lost.
    fn release_failed(&self, error: &ConnErr<C>) {
        if error.outcome_unknown() {
            self.conn.poison();
        } else {
            self.conn.defer_unlock(self.key);
        }
    }
}

impl<C> Drop for SessionLock<C>
where
    C: Deref<Target: TxConnection>,
{
    fn drop(&mut self) {
        if self.held
            && let Err(e) = run(&*self.conn, LockStatement::release(self.key))
        {
            self.release_failed(&e);
        }
    }
}
