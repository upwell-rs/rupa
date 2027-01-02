//! Fake connections that record what they are sent.

use std::future::{Future, poll_fn};
use std::num::NonZeroUsize;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use super::*;
use crate::exec::tests::Rows;

/// How a [`Conn`] answers one statement other than normally.
#[derive(Debug, Clone, Copy)]
pub(super) enum Odd {
    /// It fails.
    Fails,
    /// It writes or finds no row.
    NoRow,
    /// It writes or finds two rows.
    TwoRows,
    /// It reads back `NULL`.
    Null,
}

/// A sync connection that records each statement it is sent by its verb and
/// table. A read gives the row `7`, a write affects one row. It owes the
/// rollback it could not send, and refuses use once poisoned, as drivers do.
#[derive(Debug)]
pub(crate) struct Conn {
    dialect: DynDialect,
    sent: Mutex<Vec<String>>,
    odd: Option<(&'static str, Odd)>,
    pending: PendingRollback,
    locks: LockState,
    slot: TxSlot,
}

impl Conn {
    pub(crate) fn new(dialect: DialectId) -> Self {
        Self {
            dialect: DynDialect::new(dialect),
            sent: Mutex::default(),
            odd: None,
            pending: PendingRollback::default(),
            locks: LockState::new(dialect),
            slot: TxSlot::default(),
        }
    }

    /// Answers the statement `name` with `odd`.
    pub(super) fn with(mut self, name: &'static str, odd: Odd) -> Self {
        self.odd = Some((name, odd));
        self
    }

    /// What it was sent so far.
    pub(crate) fn sent(&self) -> Vec<String> {
        self.sent.lock().expect("unpoisoned").clone()
    }

    /// Records the owed rollback, if any, then `name`; the odd answer to it.
    fn send(&self, name: String) -> Result<Option<Odd>, Fake> {
        let odd = self.odd.filter(|(odd, _)| *odd == name).map(|(_, odd)| odd);

        self.locks.usable()?;

        let mut sent = self.sent.lock().expect("unpoisoned");

        if let Some(owed) = self.pending.statement() {
            sent.push(control_name(owed));
            self.pending.clear(owed);
        }

        sent.push(name);

        match odd {
            Some(Odd::Fails) => Err(TxError::Busy.into()),
            odd => Ok(odd),
        }
    }
}

fn control_name(statement: TxStatement) -> String {
    match statement {
        TxStatement::Begin(_) => "BEGIN".to_owned(),
        TxStatement::Commit => "COMMIT".to_owned(),
        TxStatement::Rollback => "ROLLBACK".to_owned(),
        TxStatement::Savepoint(n) => format!("SAVEPOINT {n}"),
        TxStatement::ReleaseSavepoint(n) => format!("RELEASE {n}"),
        TxStatement::RollbackToSavepoint(n) => format!("ROLLBACK TO {n}"),
    }
}

fn statement_name(statement: &Statement) -> String {
    match statement {
        Statement::Insert(insert) => format!("INSERT {}", insert.table),
        Statement::Update(update) => format!("UPDATE {}", update.table),
        Statement::Select(_) => "SELECT".to_owned(),
        other => panic!("a graph runs no {other:?}"),
    }
}

impl Engine for Conn {
    type Mode = Immediate;
}

impl sync::Executor for Conn {
    type Dialect = DynDialect;
    type Error = Fake;

    fn dialect(&self) -> &DynDialect {
        &self.dialect
    }

    fn execute(&self, statement: &Statement, expect: Expect) -> Result<Outcome, Fake> {
        let odd = self.send(statement_name(statement))?;

        Ok(match (expect, odd) {
            (Expect::Affected, Some(Odd::NoRow)) => Outcome::Affected(0),
            (Expect::Affected, Some(Odd::TwoRows)) => Outcome::Affected(2),
            (Expect::Affected, _) => Outcome::Affected(1),
            (_, Some(Odd::NoRow)) => rows(Vec::new()),
            (_, Some(Odd::TwoRows)) => rows(vec![vec![Value::I64(7)]; 2]),
            (_, Some(Odd::Null)) => row(vec![Value::Null(SqlType::I64)]),
            _ => row(vec![Value::I64(7)]),
        })
    }
}

impl sync::TxConnection for Conn {
    fn control(&self, statement: TxStatement) -> Result<(), Fake> {
        self.send(control_name(statement)).map(drop)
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

    fn clean(&self) -> Result<(), Fake> {
        Ok(self.locks.usable()?)
    }

    fn slot(&self) -> &TxSlot {
        &self.slot
    }
}

impl sync::Transactional for Conn {
    type Tx<'t> = sync::Tx<&'t Self>;

    fn begin_with(&self, options: TxOptions) -> Result<sync::Tx<&Self>, Fake> {
        sync::Tx::begin(self, options)
    }
}

/// A pool's connection is a portal; a write opens no cursor on it.
impl sync::Portal for Conn {
    type Cursor<'c> = Rows;

    fn cursor(
        &self,
        statement: Statement,
        _expect: Expect,
        _batch: Option<NonZeroUsize>,
    ) -> Result<Rows, Fake> {
        panic!("a write streams nothing, not even {statement:?}")
    }
}

/// An async connection over a [`Conn`]: it sends a statement on its first
/// poll, and leaves the one named `holds` unanswered until released.
#[derive(Debug)]
pub(crate) struct Held {
    pub(crate) conn: Conn,
    holds: Option<&'static str>,
    released: AtomicBool,
}

impl Held {
    pub(crate) fn new(conn: Conn, holds: Option<&'static str>) -> Self {
        Self {
            conn,
            holds,
            released: AtomicBool::new(false),
        }
    }

    /// Answers every statement from now on.
    pub(super) fn release(&self) {
        self.released.store(true, Ordering::Relaxed);
    }

    /// Whether every use fails, because the session's state is unknown.
    pub(super) fn is_poisoned(&self) -> bool {
        self.conn.locks.is_poisoned()
    }

    /// Waits while the statement sent last is held.
    async fn answered(&self) {
        poll_fn(|_| {
            let sent = self.conn.sent.lock().expect("unpoisoned");
            let held = sent.last().map(String::as_str) == self.holds && self.holds.is_some();

            match held && !self.released.load(Ordering::Relaxed) {
                true => Poll::Pending,
                false => Poll::Ready(()),
            }
        })
        .await;
    }
}

impl Engine for Held {
    type Mode = Awaited;
}

impl asynchronous::Executor for Held {
    type Dialect = DynDialect;
    type Error = Fake;

    fn dialect(&self) -> &DynDialect {
        &self.conn.dialect
    }

    async fn execute(&self, statement: &Statement, expect: Expect) -> Result<Outcome, Fake> {
        let outcome = sync::Executor::execute(&self.conn, statement, expect);

        self.answered().await;

        outcome
    }
}

impl asynchronous::TxConnection for Held {
    async fn control(&self, statement: TxStatement) -> Result<(), Fake> {
        let result = sync::TxConnection::control(&self.conn, statement);

        self.answered().await;

        result
    }

    fn defer_rollback(&self, depth: u32) {
        sync::TxConnection::defer_rollback(&self.conn, depth);
    }

    fn defer_unlock(&self, key: LockKey) {
        sync::TxConnection::defer_unlock(&self.conn, key);
    }

    fn poison(&self) {
        sync::TxConnection::poison(&self.conn);
    }

    fn is_dirty(&self) -> bool {
        sync::TxConnection::is_dirty(&self.conn)
    }

    async fn clean(&self) -> Result<(), Fake> {
        sync::TxConnection::clean(&self.conn)
    }

    fn slot(&self) -> &TxSlot {
        &self.conn.slot
    }
}

impl asynchronous::Transactional for Held {
    type Tx<'t> = asynchronous::Tx<&'t Self>;

    fn begin_with(
        &self,
        options: TxOptions,
    ) -> impl Future<Output = Result<asynchronous::Tx<&Self>, Fake>> + Send {
        asynchronous::Tx::begin(self, options)
    }
}
