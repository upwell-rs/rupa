//! Sync transactions on a fake connection that records what it is sent and
//! can refuse transaction-control statements.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use super::*;
use crate::dialect::{DialectId, Postgres};
use crate::error::ResultError;
use crate::exec::{Engine, ExecError, Immediate, Outcome};
use crate::ir::Statement;
use crate::lock::LockKey;
use crate::observe::{self, Slow, SqlText, StatementInfo};
use crate::query::Expect;
use crate::raw;
use crate::sync::{Executor, Transaction, Transactional, Tx, TxConnection};

#[derive(Debug, thiserror::Error)]
pub(crate) enum Fake {
    #[error(transparent)]
    Tx(#[from] TxError),
    #[error(transparent)]
    Result(#[from] ResultError),
    #[error("refused")]
    Refused,
}

impl ExecError for Fake {
    fn result_error(&self) -> Option<&ResultError> {
        match self {
            Fake::Result(e) => Some(e),
            Fake::Tx(_) | Fake::Refused => None,
        }
    }
}

/// What the connection was sent, or owes.
#[derive(Debug, PartialEq, Eq)]
enum Sent {
    Control(TxStatement),
    Statement,
    Deferred(u32),
}

/// A connection that, while `refusing`, fails transaction-control
/// statements.
#[derive(Debug, Default)]
pub(crate) struct Conn {
    refusing: AtomicBool,
    sent: Mutex<Vec<Sent>>,
    slot: TxSlot,
}

impl Conn {
    fn refuse(&self) {
        self.refusing.store(true, Ordering::Relaxed);
    }

    fn record(&self, sent: Sent) {
        self.sent.lock().expect("unpoisoned").push(sent);
    }

    /// What was sent since the last call.
    fn take_sent(&self) -> Vec<Sent> {
        std::mem::take(&mut self.sent.lock().expect("unpoisoned"))
    }
}

impl Engine for Conn {
    type Mode = Immediate;
}

impl Executor for Conn {
    type Dialect = Postgres;
    type Error = Fake;

    fn dialect(&self) -> &Postgres {
        &Postgres
    }

    fn execute(&self, statement: &Statement, _expect: Expect) -> Result<Outcome, Fake> {
        let info = StatementInfo::new(DialectId::Postgres, statement, SqlText::Runtime);

        observe::now(info, Slow::default(), || {
            self.record(Sent::Statement);

            Ok(Outcome::Affected(1))
        })
    }
}

impl TxConnection for Conn {
    fn control(&self, statement: TxStatement) -> Result<(), Fake> {
        if self.refusing.load(Ordering::Relaxed) {
            return Err(Fake::Refused);
        }

        self.record(Sent::Control(statement));

        Ok(())
    }

    fn defer_rollback(&self, depth: u32) {
        self.record(Sent::Deferred(depth));
    }

    fn defer_unlock(&self, _key: LockKey) {}

    fn poison(&self) {}

    fn is_dirty(&self) -> bool {
        false
    }

    fn clean(&self) -> Result<(), Fake> {
        Ok(())
    }

    fn slot(&self) -> &TxSlot {
        &self.slot
    }
}

impl Transactional for Conn {
    type Tx<'t> = Tx<&'t Conn>;

    fn begin_with(&self, options: TxOptions) -> Result<Tx<&Conn>, Fake> {
        Tx::begin(self, options)
    }
}

/// Sends one statement through `executor`, by `execute` and by `run`.
fn send(executor: &impl Executor<Error = Fake>) {
    let query = raw().sql("DELETE FROM users").affected();

    let executed = executor.execute(query.statement(), query.expect());
    let ran = executor.run(query);

    assert!(matches!(executed, Ok(Outcome::Affected(1))));
    assert!(matches!(ran, Ok(1)));
}

fn begun() -> Sent {
    Sent::Control(TxStatement::Begin(TxOptions::default()))
}

#[test]
fn statements_run_on_the_connection_through_a_transaction_and_its_savepoint() {
    let conn = Conn::default();
    let tx = conn.begin().expect("begun");
    let savepoint = tx.begin().expect("a savepoint");

    send(&savepoint);
    savepoint.commit().expect("released");
    send(&tx);
    tx.commit().expect("committed");

    assert_eq!(
        conn.take_sent(),
        [
            begun(),
            Sent::Control(TxStatement::Savepoint(1)),
            Sent::Statement,
            Sent::Statement,
            Sent::Control(TxStatement::ReleaseSavepoint(1)),
            Sent::Statement,
            Sent::Statement,
            Sent::Control(TxStatement::Commit),
        ]
    );
}

#[test]
fn an_explicit_rollback_is_sent_once() {
    let conn = Conn::default();
    let tx = conn.begin().expect("begun");

    tx.begin()
        .expect("a savepoint")
        .rollback()
        .expect("rolled back to it");
    tx.rollback().expect("rolled back");

    assert_eq!(
        conn.take_sent(),
        [
            begun(),
            Sent::Control(TxStatement::Savepoint(1)),
            Sent::Control(TxStatement::RollbackToSavepoint(1)),
            Sent::Control(TxStatement::Rollback),
        ]
    );
}

#[test]
fn a_dropped_transaction_is_rolled_back_at_once() {
    let conn = Conn::default();
    let tx = conn.begin().expect("begun");

    drop(tx.begin().expect("a savepoint"));
    drop(tx);

    assert_eq!(
        conn.take_sent(),
        [
            begun(),
            Sent::Control(TxStatement::Savepoint(1)),
            Sent::Control(TxStatement::RollbackToSavepoint(1)),
            Sent::Control(TxStatement::Rollback),
        ]
    );
    assert!(!conn.slot().is_open());
}

#[test]
fn a_refused_commit_leaves_the_rollback_deferred() {
    let conn = Conn::default();
    let tx = conn.begin().expect("begun");

    conn.refuse();

    assert!(matches!(tx.commit(), Err(Fake::Refused)));
    assert_eq!(conn.take_sent(), [begun(), Sent::Deferred(0)]);
    assert!(!conn.slot().is_open());
}

#[test]
fn a_refused_begin_opens_no_transaction() {
    let conn = Conn::default();

    conn.refuse();

    assert!(matches!(conn.begin(), Err(Fake::Refused)));
    assert!(conn.take_sent().is_empty());
    assert!(!conn.slot().is_open());
}

// With a feature that listens, the guard keeps what it reports.
#[cfg(not(feature = "tracing"))]
#[test]
fn a_transaction_does_not_grow_while_nothing_listens() {
    let unobserved = size_of::<(&Conn, u32, bool)>();

    assert_eq!(size_of::<Tx<&Conn>>(), unobserved);
}
