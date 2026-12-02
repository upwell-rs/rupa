//! What a [`Checkout`] does with a connection returned in each state, on a
//! fake connection whose state the tests set.

use std::future::{Future, ready};
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll, Waker};

use deadpool::managed::RecycleResult;

use super::*;
use crate::asynchronous::{Executor, Transaction as _, Transactional as _};
use crate::dialect::Postgres;
use crate::error::{ResultError, TxError};
use crate::exec::{Awaited, Engine, ExecError, Outcome};
use crate::ir::{Statement, TxStatement};
use crate::lock::{LockKey, LockNamespace};
use crate::query::Expect;
use crate::tx::TxSlot;

/// The fake's error.
#[derive(Debug, thiserror::Error)]
enum Fake {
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

/// A connection that owes a rollback once a transaction is dropped on it,
/// and whose lock and session state the tests set.
#[derive(Debug, Default)]
struct Conn {
    rollback_owed: AtomicBool,
    lock_owed: AtomicBool,
    session_state: AtomicBool,
    slot: TxSlot,
}

impl Engine for Conn {
    type Completion = Awaited;
}

impl Executor for Conn {
    type Dialect = Postgres;
    type Error = Fake;

    fn dialect(&self) -> &Postgres {
        &Postgres
    }

    fn execute(
        &self,
        _statement: &Statement,
        _expect: Expect,
    ) -> impl Future<Output = Result<Outcome, Fake>> + Send {
        ready(Ok(Outcome::Affected(1)))
    }
}

impl TxConnection for Conn {
    fn control(&self, _statement: TxStatement) -> impl Future<Output = Result<(), Fake>> + Send {
        ready(Ok(()))
    }

    fn defer_rollback(&self, _depth: u32) {
        self.rollback_owed.store(true, Ordering::Relaxed);
    }

    fn defer_unlock(&self, _key: LockKey) {
        self.lock_owed.store(true, Ordering::Relaxed);
    }

    fn poison(&self) {
        self.lock_owed.store(true, Ordering::Relaxed);
    }

    fn is_dirty(&self) -> bool {
        self.rollback_owed.load(Ordering::Relaxed) || self.lock_owed.load(Ordering::Relaxed)
    }

    fn owes_lock_release(&self) -> bool {
        self.lock_owed.load(Ordering::Relaxed)
    }

    fn holds_session_state(&self) -> bool {
        self.session_state.load(Ordering::Relaxed)
    }

    fn clean(&self) -> impl Future<Output = Result<(), Fake>> + Send {
        self.rollback_owed.store(false, Ordering::Relaxed);

        ready(Ok(()))
    }

    fn slot(&self) -> &TxSlot {
        &self.slot
    }
}

/// Opens fake connections; recycling cleans them, as drivers do.
struct Fakes;

impl Manager for Fakes {
    type Type = Conn;
    type Error = Fake;

    async fn create(&self) -> Result<Conn, Fake> {
        Ok(Conn::default())
    }

    async fn recycle(&self, conn: &mut Conn, _metrics: &Metrics) -> RecycleResult<Fake> {
        conn.clean().await.map_err(RecycleError::Backend)
    }
}

/// Polls `future` to its output; nothing here waits.
fn now<F: Future>(future: F) -> F::Output {
    let mut cx = Context::from_waker(Waker::noop());

    match pin!(future).poll(&mut cx) {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("the fake never waits"),
    }
}

fn pool() -> Pool<Fakes> {
    Pool::builder(Fakes)
        .max_size(1)
        .build()
        .expect("no runtime is needed without timeouts")
}

fn checkout(pool: &Pool<Fakes>, retention: Retention) -> Pooled<Checkout<Fakes>> {
    now(get_with(pool, retention, |_| Fake::Tx(TxError::Closed))).expect("checked out")
}

/// The pool's open connections after `prepare` ran on one checked out with
/// `retention` and it was returned.
fn size_after(retention: Retention, prepare: impl FnOnce(&Pooled<Checkout<Fakes>>)) -> usize {
    let pool = pool();
    let conn = checkout(&pool, retention);

    prepare(&conn);
    drop(conn);

    pool.status().size
}

fn drop_open_tx(conn: &Pooled<Checkout<Fakes>>) {
    drop(now(conn.begin()).expect("begun"));
}

#[test]
fn a_clean_connection_is_returned() {
    for retention in [Retention::Close, Retention::Keep] {
        assert_eq!(size_after(retention, |_| {}), 1, "{retention:?}");
        assert_eq!(
            size_after(retention, |conn| {
                now(now(conn.begin()).expect("begun").commit()).expect("committed");
            }),
            1,
            "{retention:?}"
        );
    }
}

#[test]
fn a_dropped_open_transaction_closes_the_connection() {
    assert_eq!(size_after(Retention::Close, drop_open_tx), 0);
}

#[test]
fn a_single_connection_database_keeps_it_for_the_next_checkout() {
    let pool = pool();
    let conn = checkout(&pool, Retention::Keep);

    drop_open_tx(&conn);
    drop(conn);

    assert_eq!(pool.status().size, 1, "kept");

    let conn = checkout(&pool, Retention::Keep);

    assert!(!conn.is_dirty(), "rolled back when recycled");
}

#[test]
fn owed_lock_releases_and_session_state_always_close() {
    for retention in [Retention::Close, Retention::Keep] {
        let lock = size_after(retention, |conn| {
            conn.defer_unlock(LockNamespace::new("t").key("k"))
        });
        let session = size_after(retention, |conn| {
            conn.session_state.store(true, Ordering::Relaxed);
        });

        assert_eq!(lock, 0, "{retention:?}");
        assert_eq!(session, 0, "{retention:?}");
    }
}
