//! A sync connection that records what it is sent and can refuse
//! transaction-control statements.

use std::mem;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use super::Fake;
use crate::dialect::{DialectId, Postgres};
use crate::exec::{Engine, Immediate, Outcome};
use crate::ir::{Statement, TxStatement};
use crate::lock::LockKey;
use crate::observe::{self, Slow, SqlText, StatementInfo};
use crate::query::Expect;
use crate::sync::{Executor, Transactional, Tx, TxConnection};
use crate::tx::{TxOptions, TxSlot};

/// What the connection was sent, or owes.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Sent {
    /// A transaction-control statement.
    Control(TxStatement),
    /// Any other statement.
    Statement,
    /// A rollback to this depth, not sent.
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
    /// Refuses transaction-control statements from now on.
    pub(crate) fn refuse(&self) {
        self.refusing.store(true, Ordering::Relaxed);
    }

    fn record(&self, sent: Sent) {
        self.sent.lock().expect("unpoisoned").push(sent);
    }

    /// What was sent since the last call.
    pub(crate) fn take_sent(&self) -> Vec<Sent> {
        mem::take(&mut self.sent.lock().expect("unpoisoned"))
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
