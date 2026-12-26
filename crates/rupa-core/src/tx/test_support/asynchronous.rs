//! An async connection whose transaction-control statements can be held in
//! flight, and polling without a runtime.

use std::future::{self, Future, poll_fn};
use std::num::NonZeroUsize;
use std::pin::{Pin, pin};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll, Waker, ready};

use super::{Fake, OneRow, probe};
use crate::asynchronous::{Executor, Portal, Snapshot, Transactional, Tx, TxConnection};
use crate::connection::DynPortal;
use crate::dialect::{DialectId, Postgres};
use crate::exec::{Awaited, Engine, Outcome};
use crate::ir::{Statement, TxStatement};
use crate::lock::{LockKey, LockState};
use crate::observe::{self, Slow, SqlText, StatementInfo};
use crate::query::Expect;
use crate::row::{AsyncRowCursor, Row};
use crate::tx::{PendingRollback, TxOptions, TxSlot};

/// A connection that records each statement it sends and, while `held`,
/// leaves transaction-control statements unanswered; it can refuse them too.
/// It defers and sends
/// owed rollbacks, and refuses use once poisoned, as async drivers do.
#[derive(Debug)]
pub(crate) struct HeldConn {
    held: AtomicBool,
    refusing: AtomicBool,
    sent: Mutex<Vec<TxStatement>>,
    pending: PendingRollback,
    locks: LockState,
    slot: TxSlot,
}

impl HeldConn {
    pub(crate) fn new() -> Self {
        Self {
            held: AtomicBool::new(false),
            refusing: AtomicBool::new(false),
            sent: Mutex::default(),
            pending: PendingRollback::default(),
            locks: LockState::new(DialectId::Postgres),
            slot: TxSlot::default(),
        }
    }

    /// Refuses transaction-control statements from now on.
    #[cfg(feature = "tracing")]
    pub(crate) fn refuse(&self) {
        self.refusing.store(true, Ordering::Relaxed);
    }

    /// Leaves transaction-control statements unanswered while `held`.
    pub(crate) fn hold(&self, held: bool) {
        self.held.store(held, Ordering::Relaxed);
    }

    /// The transaction-control statements sent so far.
    pub(crate) fn sent(&self) -> Vec<TxStatement> {
        self.sent.lock().expect("unpoisoned").clone()
    }

    pub(crate) fn is_poisoned(&self) -> bool {
        self.locks.is_poisoned()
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

impl Default for HeldConn {
    fn default() -> Self {
        Self::new()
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
        if self.conn.refusing.load(Ordering::Relaxed) {
            return Poll::Ready(Err(Fake::Refused));
        }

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

impl Engine for HeldConn {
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

        observe::awaited(info, Slow::default(), future::ready(outcome))
    }

    fn portal(&self) -> Option<&dyn DynPortal<Awaited>> {
        Some(self)
    }
}

impl Portal for HeldConn {
    type Cursor<'c> = OneRow<'c, HeldConn>;

    /// Sends nothing: the first poll does.
    fn cursor<'c>(
        &'c self,
        _statement: Statement,
        _expect: Expect,
        _batch: Option<NonZeroUsize>,
    ) -> Result<OneRow<'c, HeldConn>, Fake> {
        Ok(OneRow::new(self))
    }
}

impl AsyncRowCursor for OneRow<'_, HeldConn> {
    type Error = Fake;

    fn poll_next_row(&mut self, cx: &mut Context<'_>) -> Poll<Option<Result<&dyn Row, Fake>>> {
        if let Err(e) = ready!(pin!(self.conn.execute(&probe(), Expect::Many)).poll(cx)) {
            return Poll::Ready(Some(Err(e)));
        }

        Poll::Ready(self.next().map(Ok))
    }

    fn poll_beside(
        &mut self,
        cx: &mut Context<'_>,
        statement: &Statement,
        expect: Expect,
    ) -> Poll<Option<Result<Outcome, Fake>>> {
        pin!(self.conn.execute(statement, expect))
            .poll(cx)
            .map(Some)
    }

    fn poll_end(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Fake>> {
        pin!(self.conn.execute(&probe(), Expect::Affected))
            .poll(cx)
            .map_ok(drop)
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
        future::ready(self.send(None))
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

/// A snapshot on `conn` whose `BEGIN` was answered.
pub(crate) fn open(conn: &HeldConn) -> Snapshot<'_, HeldConn> {
    let mut snapshot = Snapshot::claim(conn)
        .expect("the slot is free")
        .expect("no transaction is open");
    let begin = snapshot.begin();

    snapshot.answered(&now(conn.control(begin)));

    assert!(snapshot.is_open());

    snapshot
}

/// Reads `cursor` to its end and counts its rows, with a statement beside
/// each, then ends it.
pub(crate) fn read_async(cursor: &mut impl AsyncRowCursor) -> usize {
    let mut rows = 0;

    while let Some(read) = now(poll_fn(|cx| {
        cursor
            .poll_next_row(cx)
            .map(|row| row.map(|row| row.is_ok()))
    })) {
        let beside = now(poll_fn(|cx| {
            cursor.poll_beside(cx, &probe(), Expect::Affected)
        }));

        assert!(read);
        assert!(matches!(beside, Some(Ok(_))));

        rows += 1;
    }

    assert!(now(poll_fn(|cx| cursor.poll_end(cx))).is_ok());

    rows
}
