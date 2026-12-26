//! A driver's own `run` is reached through every handle that forwards it,
//! and a pool runs a page past the end and its count on one checkout.

use std::num::NonZeroUsize;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::asynchronous::{self, Blocking};
use crate::builder::{count_param, paged};
use crate::connection::Connection;
use crate::dialect::Postgres;
use crate::error::{ResultError, RowError, TxError};
use crate::ir::{
    ColumnRef, Direction, ExprNode, FromClause, OrderBy, Select, Statement, TableRef, TxStatement,
};
use crate::lock::LockKey;
use crate::page::Paged;
use crate::pool::{PoolStatus, Pooled};
use crate::query::{AffectedResult, Expect, Output, Query, QueryResult};
use crate::raw;
use crate::row::{Row, RowCursor, ValueRows};
use crate::security::{SecureTx, SecurityContext};
use crate::sync::{self, Tx};
use crate::tx::{TxOptions, TxSlot};
use crate::value::Value;

/// The fake's error.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Fake {
    #[error(transparent)]
    Tx(#[from] TxError),
    #[error(transparent)]
    Result(#[from] ResultError),
    #[error(transparent)]
    Row(#[from] RowError),
}

impl ExecError for Fake {
    fn result_error(&self) -> Option<&ResultError> {
        match self {
            Fake::Result(e) => Some(e),
            Fake::Tx(_) | Fake::Row(_) => None,
        }
    }
}

/// A sync connection that overrides `run` to count the queries handed to
/// it. A statement for rows returns none, one for exactly one row (a
/// page's count) returns 12, and anything else affects one row.
#[derive(Debug, Default)]
struct Conn {
    runs: AtomicUsize,
    slot: TxSlot,
}

impl Conn {
    /// The queries its `run` was handed since the last call.
    fn take_runs(&self) -> usize {
        self.runs.swap(0, Ordering::Relaxed)
    }
}

/// What the fake answers a statement that expects `expect` with.
fn outcome(expect: Expect) -> Outcome {
    match expect {
        Expect::Many => Outcome::Rows(Box::new(ValueRows::new(Vec::new()))),
        Expect::ExactlyOne => Outcome::Rows(Box::new(ValueRows::new(vec![vec![Value::I64(12)]]))),
        _ => Outcome::Affected(1),
    }
}

impl Engine for Conn {
    type Mode = Immediate;
}

impl sync::Executor for Conn {
    type Dialect = Postgres;
    type Error = Fake;

    fn dialect(&self) -> &Postgres {
        &Postgres
    }

    fn execute(&self, _statement: &Statement, expect: Expect) -> Result<Outcome, Fake> {
        Ok(outcome(expect))
    }

    fn run<R: QueryResult>(&self, query: Query<R>) -> Result<R, Fake> {
        self.runs.fetch_add(1, Ordering::Relaxed);
        query.ensure_runnable()?;

        let outcome = self.execute(query.statement(), query.expect())?;

        let mut step = query.finish(outcome)?;

        loop {
            match step {
                Step::Done(result) => return Ok(result),
                Step::Then(pending) => {
                    let outcome = self.execute(pending.statement(), pending.expect())?;

                    step = pending.resume(outcome)?;
                }
            }
        }
    }
}

impl sync::TxConnection for Conn {
    fn control(&self, _statement: TxStatement) -> Result<(), Fake> {
        Ok(())
    }

    fn defer_rollback(&self, _depth: u32) {}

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

impl sync::Transactional for Conn {
    type Tx<'t> = Tx<&'t Self>;

    fn begin_with(&self, options: TxOptions) -> Result<Tx<&Self>, Fake> {
        Tx::begin(self, options)
    }
}

/// The rows a cursor of [`Conn`] reads: none.
pub(crate) struct Rows(ValueRows);

impl RowCursor for Rows {
    type Error = Fake;

    fn next_row(&mut self) -> Option<Result<&dyn Row, Fake>> {
        self.0.next_row().map(|row| row.map_err(Fake::from))
    }
}

impl sync::Portal for Conn {
    type Cursor<'c> = Rows;

    fn cursor(
        &self,
        _statement: Statement,
        _expect: Expect,
        _batch: Option<NonZeroUsize>,
    ) -> Result<Rows, Fake> {
        Ok(Rows(ValueRows::new(Vec::new())))
    }
}

/// A pool of one shared connection, such as a [`Conn`], that counts its
/// checkouts.
#[derive(Debug, Default)]
pub(crate) struct Shared<C> {
    conn: Arc<C>,
    gets: AtomicUsize,
}

impl<C> Shared<C> {
    /// The pool of `conn`, not yet checked out.
    pub(crate) fn new(conn: C) -> Self {
        Self {
            conn: Arc::new(conn),
            gets: AtomicUsize::new(0),
        }
    }

    /// How often the connection was checked out.
    pub(crate) fn gets(&self) -> usize {
        self.gets.load(Ordering::Relaxed)
    }
}

impl<C> sync::Pool for Shared<C>
where
    C: sync::TxConnection + sync::Portal + Send + Sync + 'static,
{
    type Conn = Pooled<Arc<C>>;

    fn get(&self) -> Result<Pooled<Arc<C>>, C::Error> {
        self.gets.fetch_add(1, Ordering::Relaxed);

        Ok(Pooled::new(Arc::clone(&self.conn)))
    }

    fn status(&self) -> PoolStatus {
        PoolStatus::default()
    }
}

crate::pool_executor!(
    sync,
    [C: sync::TxConnection + sync::Portal + Send + Sync + 'static]
    Shared<C>,
    |pool| pool.conn.dialect()
);

/// A result that is not `Send`: the affected-row count behind an `Rc`.
struct Local(Rc<u64>);

impl QueryResult for Local {
    fn from_output(output: Output<'_>) -> Result<Self, ResultError> {
        match output {
            Output::Affected(n) => Ok(Self(Rc::new(n))),
            Output::Rows(_) => Err(ResultError::ShapeMismatch),
        }
    }
}

impl AffectedResult for Local {}

/// A statement that affects one row on the fake.
fn update() -> Query<u64> {
    raw().sql("UPDATE notes SET pinned = TRUE").affected()
}

/// Page 6 of notes, two to a page: past the end, since the fake has none.
fn past_the_end() -> Query<Paged<i64>> {
    let id = || ExprNode::Column(ColumnRef::new("id"));

    paged(
        Select {
            from: FromClause::Table(TableRef::new("notes")),
            projection: vec![id()],
            filter: None,
            group_by: Vec::new(),
            having: None,
            order_by: vec![OrderBy {
                expr: id(),
                direction: Direction::Asc,
            }],
            limit: Some(count_param(2)),
            offset: Some(count_param(10)),
        },
        None,
    )
}

/// Asserts that `update` affected its row through `conn`'s own `run`.
fn assert_ran(conn: &Conn, case: &str, result: Result<u64, Fake>) {
    assert_eq!(result.expect(case), 1, "{case}: the update's result");
    assert_eq!(conn.take_runs(), 1, "{case}: through the driver's `run`");
}

#[test]
fn sync_handles_reach_the_drivers_run() {
    let conn = Conn::default();

    assert_ran(&conn, "&", update().execute(&&conn));
    assert_ran(&conn, "Box", update().execute(&Box::new(&conn)));
    assert_ran(&conn, "Rc", update().execute(&Rc::new(&conn)));
    assert_ran(&conn, "Arc", update().execute(&Arc::new(&conn)));
    assert_ran(&conn, "Pooled", update().execute(&Pooled::new(&conn)));
    assert_ran(
        &conn,
        "complete",
        now(Connection::complete(&conn, update())),
    );
    assert_ran(&conn, "complete_now", sync::complete_now(&conn, update()));

    let tx = Tx::begin(&conn, TxOptions::default()).expect("begins");

    assert_ran(&conn, "Tx", update().execute(&tx));

    let secure = SecureTx::from_parts(tx, SecurityContext::new());

    assert_ran(&conn, "SecureTx", update().execute(&secure));
}

#[test]
fn async_handles_reach_the_drivers_run() {
    let blocking = Blocking(Conn::default());
    let conn = &blocking.0;

    assert_ran(conn, "Blocking", now(update().execute(&blocking)));
    assert_ran(conn, "&", now(update().execute(&&blocking)));
    assert_ran(conn, "Box", now(update().execute(&Box::new(&blocking))));
    assert_ran(conn, "Arc", now(update().execute(&Arc::new(&blocking))));
    assert_ran(
        conn,
        "Pooled",
        now(update().execute(&Pooled::new(&blocking))),
    );
    assert_ran(
        conn,
        "complete",
        now(Connection::complete(&blocking, update())),
    );

    let tx = now(asynchronous::Tx::begin(&blocking, TxOptions::default())).expect("begins");

    assert_ran(conn, "Tx", now(update().execute(&tx)));

    let secure = SecureTx::from_parts(tx, SecurityContext::new());

    assert_ran(conn, "SecureTx", now(update().execute(&secure)));
}

#[test]
fn a_pool_hands_run_to_a_checked_out_connection() {
    let pool = Shared::default();

    assert_ran(&pool.conn, "pool_executor!", update().execute(&pool));
    assert_eq!(pool.gets.load(Ordering::Relaxed), 1);
}

#[test]
fn a_page_past_the_end_counts_on_the_pages_checkout() {
    let pool = Shared::<Conn>::default();

    let page = past_the_end().execute(&pool).expect("pages");

    assert!(page.items.is_empty(), "the page is past the end");
    assert_eq!(page.total, 12, "the rows were counted");
    assert_eq!(
        pool.gets.load(Ordering::Relaxed),
        1,
        "one checkout for the page and its count"
    );
    assert_eq!(pool.conn.take_runs(), 1, "through the driver's `run`");
}

#[test]
fn a_result_that_is_not_send_completes_through_the_public_path() {
    let conn = Conn::default();
    let query = raw().sql("UPDATE notes SET pinned = TRUE").build::<Local>();

    let result = sync::complete_now(&conn, query).expect("completes");

    assert_eq!(*result.0, 1);
    assert_eq!(conn.take_runs(), 1, "through the driver's `run`");
}
