//! Async transactions on a fake connection whose transaction-control
//! statements can be held in flight: sent on their first poll, never
//! answered while held.

use std::future::Future;
use std::pin::{Pin, pin};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll, Waker};

use super::*;
use crate::asynchronous::{Executor, Transaction, Transactional, Tx, TxConnection};
use crate::dialect::{DialectId, Postgres};
use crate::error::ResultError;
use crate::exec::{Awaited, ExecError, Outcome};
use crate::ir::Statement;
use crate::lock::{LockKey, LockNamespace, LockState};
use crate::observe::{self, Slow, SqlText, StatementInfo};
use crate::query::Expect;

/// The fake's error: only the typed errors the guards raise themselves.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Fake {
    #[error(transparent)]
    Tx(#[from] TxError),
    #[error(transparent)]
    Result(#[from] ResultError),
}

impl ExecError for Fake {
    fn result_error(&self) -> Option<&ResultError> {
        match self {
            Fake::Result(e) => Some(e),
            Fake::Tx(_) => None,
        }
    }
}

/// A connection that records each statement it sends and, while `held`,
/// leaves transaction-control statements unanswered. It defers and sends
/// owed rollbacks, and refuses use once poisoned, as async drivers do.
#[derive(Debug)]
pub(crate) struct HeldConn {
    held: AtomicBool,
    sent: Mutex<Vec<TxStatement>>,
    pending: PendingRollback,
    locks: LockState,
    slot: TxSlot,
}

impl HeldConn {
    pub(crate) fn new() -> Self {
        Self {
            held: AtomicBool::new(false),
            sent: Mutex::default(),
            pending: PendingRollback::default(),
            locks: LockState::new(DialectId::Postgres),
            slot: TxSlot::default(),
        }
    }

    pub(crate) fn hold(&self, held: bool) {
        self.held.store(held, Ordering::Relaxed);
    }

    fn sent(&self) -> Vec<TxStatement> {
        self.sent.lock().expect("unpoisoned").clone()
    }

    /// Sends the owed rollback, if any, then `statement`, if any.
    fn send(&self, statement: Option<TxStatement>) -> Result<(), Fake> {
        self.locks.usable()?;

        let mut sent = self.sent.lock().expect("unpoisoned");

        if let Some(owed) = self.pending.statement() {
            sent.push(owed);
            self.pending.clear(owed);
        }

        sent.extend(statement);

        Ok(())
    }
}

/// A transaction-control statement: sent on its first poll, then answered
/// once the connection is no longer held.
struct Control<'c> {
    conn: &'c HeldConn,
    statement: TxStatement,
    sent: bool,
}

impl Future for Control<'_> {
    type Output = Result<(), Fake>;

    fn poll(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Self::Output> {
        if !self.sent {
            self.sent = true;

            if let Err(e) = self.conn.send(Some(self.statement)) {
                return Poll::Ready(Err(e));
            }
        }

        if self.conn.held.load(Ordering::Relaxed) {
            Poll::Pending
        } else {
            Poll::Ready(Ok(()))
        }
    }
}

impl crate::exec::Engine for HeldConn {
    type Mode = Awaited;
}

impl Executor for HeldConn {
    type Dialect = Postgres;
    type Error = Fake;

    fn dialect(&self) -> &Postgres {
        &Postgres
    }

    fn execute(
        &self,
        statement: &Statement,
        _expect: Expect,
    ) -> impl Future<Output = Result<Outcome, Fake>> + Send {
        let info = StatementInfo::new(DialectId::Postgres, statement, SqlText::Runtime);
        let outcome = self
            .locks
            .usable()
            .map(|()| Outcome::Affected(1))
            .map_err(Fake::from);

        observe::awaited(info, Slow::default(), std::future::ready(outcome))
    }
}

impl TxConnection for HeldConn {
    fn control(&self, statement: TxStatement) -> impl Future<Output = Result<(), Fake>> + Send {
        Control {
            conn: self,
            statement,
            sent: false,
        }
    }

    fn defer_rollback(&self, depth: u32) {
        self.pending.defer(depth);
    }

    fn defer_unlock(&self, key: LockKey) {
        self.locks.defer(key);
    }

    fn poison(&self) {
        self.locks.poison();
    }

    fn is_dirty(&self) -> bool {
        self.pending.is_pending() || self.locks.is_pending()
    }

    fn owes_lock_release(&self) -> bool {
        self.locks.owes_release(self.pending.is_pending())
    }

    fn clean(&self) -> impl Future<Output = Result<(), Fake>> + Send {
        std::future::ready(self.send(None))
    }

    fn slot(&self) -> &TxSlot {
        &self.slot
    }
}

impl Transactional for HeldConn {
    type Tx<'t> = Tx<&'t HeldConn>;

    fn begin_with(
        &self,
        options: TxOptions,
    ) -> impl Future<Output = Result<Tx<&HeldConn>, Fake>> + Send {
        Tx::begin(self, options)
    }
}

/// Polls `future` once, then drops it: `true` if it was still pending.
pub(crate) fn poll_once_and_drop<F: Future>(future: F) -> bool {
    let mut cx = Context::from_waker(Waker::noop());

    pin!(future).poll(&mut cx).is_pending()
}

/// Polls `future` to its output; it must not wait.
pub(crate) fn now<F: Future>(future: F) -> F::Output {
    let mut cx = Context::from_waker(Waker::noop());

    match pin!(future).poll(&mut cx) {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("the connection is not held"),
    }
}

/// Asserts `conn` is poisoned: it refuses statements, `clean` and new
/// transactions, and a pool would discard it rather than keep it idle.
fn assert_poisoned(conn: &HeldConn) {
    let probe = LockState::release(LockKey::new(LockNamespace::new("probe"), 1));

    assert!(conn.is_dirty(), "a pool must not reuse it as it is");
    assert!(conn.owes_lock_release(), "a pool discards it");
    assert!(
        matches!(now(conn.clean()), Err(Fake::Tx(TxError::Poisoned))),
        "it cannot be cleaned"
    );
    assert!(
        matches!(
            now(conn.execute(&probe, Expect::Affected)),
            Err(Fake::Tx(TxError::Poisoned))
        ),
        "it refuses statements"
    );
    assert!(
        matches!(now(conn.begin()), Err(Fake::Tx(TxError::Poisoned))),
        "it refuses a new transaction"
    );
}

#[test]
fn a_begin_cancelled_in_flight_poisons_the_connection() {
    let conn = HeldConn::new();

    conn.hold(true);

    assert!(poll_once_and_drop(conn.begin()), "BEGIN is in flight");

    conn.hold(false);

    assert_eq!(conn.sent(), [TxStatement::Begin(TxOptions::default())]);
    assert!(!conn.slot().is_open(), "no transaction is tracked");
    assert_poisoned(&conn);
    assert_eq!(
        conn.sent(),
        [TxStatement::Begin(TxOptions::default())],
        "nothing is sent on a guess afterwards"
    );
}

#[test]
fn a_savepoint_cancelled_in_flight_poisons_the_connection() {
    let conn = HeldConn::new();
    let tx = now(conn.begin()).expect("begun");

    conn.hold(true);

    assert!(poll_once_and_drop(tx.begin()), "SAVEPOINT is in flight");

    conn.hold(false);
    drop(tx);

    assert!(
        !conn.slot().is_open(),
        "the dropped transaction freed its slot"
    );
    assert_poisoned(&conn);
    assert_eq!(
        conn.sent(),
        [
            TxStatement::Begin(TxOptions::default()),
            TxStatement::Savepoint(1),
        ],
        "neither `ROLLBACK TO` an unknown savepoint nor the owed `ROLLBACK` is sent"
    );
}

/// Cancels `tx`'s `commit` (or `rollback`) in flight: `true` if it was.
fn cancel_finish(tx: Tx<&HeldConn>, commit: bool) -> bool {
    if commit {
        poll_once_and_drop(tx.commit())
    } else {
        poll_once_and_drop(tx.rollback())
    }
}

#[test]
fn a_finish_cancelled_in_flight_poisons_the_connection() {
    let finishes = [
        ("commit", true, TxStatement::Commit),
        ("rollback", false, TxStatement::Rollback),
    ];

    for (name, commit, statement) in finishes {
        let conn = HeldConn::new();
        let tx = now(conn.begin()).expect("begun");

        conn.hold(true);

        assert!(cancel_finish(tx, commit), "{name}: in flight");

        conn.hold(false);

        assert!(!conn.slot().is_open(), "{name}: the slot is freed");
        assert_poisoned(&conn);
        assert_eq!(
            conn.sent(),
            [TxStatement::Begin(TxOptions::default()), statement],
            "{name}: never retried, and no rollback sent on a guess"
        );
    }
}

#[test]
fn a_savepoint_finish_cancelled_in_flight_poisons_the_connection() {
    let finishes = [
        ("release", true, TxStatement::ReleaseSavepoint(1)),
        ("rollback to", false, TxStatement::RollbackToSavepoint(1)),
    ];

    for (name, commit, statement) in finishes {
        let conn = HeldConn::new();
        let tx = now(conn.begin()).expect("begun");
        let savepoint = now(tx.begin()).expect("a savepoint");

        conn.hold(true);

        assert!(cancel_finish(savepoint, commit), "{name}: in flight");

        conn.hold(false);
        drop(tx);

        assert_poisoned(&conn);
        assert_eq!(
            conn.sent().last(),
            Some(&statement),
            "{name}: nothing is sent after it"
        );
    }
}

#[test]
fn a_begin_dropped_before_its_first_poll_sends_nothing() {
    let conn = HeldConn::new();

    drop(conn.begin());

    assert!(conn.sent().is_empty());
    assert!(!conn.is_dirty(), "nothing was sent, so nothing is unknown");
}

#[test]
fn transactions_that_finish_leave_the_connection_usable() {
    let conn = HeldConn::new();
    let tx = now(conn.begin()).expect("begun");
    let savepoint = now(tx.begin()).expect("a savepoint");

    now(savepoint.commit()).expect("released");
    now(tx.commit()).expect("committed");

    assert!(!conn.is_dirty());

    drop(now(conn.begin()).expect("begun again"));

    assert!(
        !conn.locks.is_poisoned(),
        "a dropped transaction only owes its rollback"
    );
    assert!(!conn.owes_lock_release(), "a pool keeps the connection");

    now(conn.clean()).expect("the owed rollback is sent");

    assert!(!conn.is_dirty());
    assert_eq!(
        conn.sent(),
        [
            TxStatement::Begin(TxOptions::default()),
            TxStatement::Savepoint(1),
            TxStatement::ReleaseSavepoint(1),
            TxStatement::Commit,
            TxStatement::Begin(TxOptions::default()),
            TxStatement::Rollback,
        ]
    );
}

#[test]
fn a_begin_refused_before_it_is_sent_does_not_poison() {
    let conn = HeldConn::new();
    let first = now(conn.begin()).expect("begun");

    assert!(
        matches!(now(conn.begin()), Err(Fake::Tx(TxError::AlreadyOpen))),
        "one transaction per connection"
    );

    drop(first);

    assert!(
        !conn.locks.is_poisoned(),
        "a refused BEGIN has a known outcome"
    );
}

#[test]
fn statements_and_explicit_rollbacks_go_through_savepoints() {
    let conn = HeldConn::new();
    let tx = now(conn.begin()).expect("begun");
    let savepoint = now(tx.begin()).expect("a savepoint");
    let probe = LockState::release(LockKey::new(LockNamespace::new("probe"), 1));

    let outcome = now(savepoint.execute(&probe, Expect::Affected));

    now(savepoint.rollback()).expect("rolled back to the savepoint");
    now(tx.rollback()).expect("rolled back");

    assert!(matches!(outcome, Ok(Outcome::Affected(1))));
    assert!(!conn.is_dirty());
    assert_eq!(
        conn.sent(),
        [
            TxStatement::Begin(TxOptions::default()),
            TxStatement::Savepoint(1),
            TxStatement::RollbackToSavepoint(1),
            TxStatement::Rollback,
        ]
    );
}

// With a feature that listens, the guard keeps what it reports.
#[cfg(not(feature = "tracing"))]
#[test]
fn a_transaction_does_not_grow_while_nothing_listens() {
    let unobserved = size_of::<(&HeldConn, u32, bool)>();

    assert_eq!(size_of::<Tx<&HeldConn>>(), unobserved);
}
