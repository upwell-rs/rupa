//! What the pools add to: how long a connection was waited for, and how often
//! none came in time.

use std::future::Future;
use std::pin::pin;
use std::task::Poll;
use std::thread;
use std::time::Duration;

use deadpool::Runtime;
use deadpool::managed::{Manager, Metrics, Pool, RecycleResult};

use super::capture::{recorded_during, series};
use crate::asynchronous::{Pool as _, SingleConnection};
use crate::config::PoolConfig;
use crate::dialect::{DialectId, Postgres};
use crate::observe::Work;
use crate::observe::test_support::poll;
use crate::pool::{deadpool as glue, r2d2 as sync_glue};
use crate::sync::{Pool as _, Transaction as _, Transactional as _, TxConnection as _};
use crate::tx::test_support::Fake;
use crate::tx::test_support::asynchronous::{HeldConn, now};
use crate::tx::test_support::sync::Conn;

const SUCCEEDED: &str =
    r#"histogram rupa_pool_acquire_duration_seconds{dialect="postgresql",outcome="succeeded"}"#;
const FAILED: &str =
    r#"histogram rupa_pool_acquire_duration_seconds{dialect="postgresql",outcome="failed"}"#;
const CANCELLED: &str =
    r#"histogram rupa_pool_acquire_duration_seconds{dialect="postgresql",outcome="cancelled"}"#;
const TIMED_OUT: &str = r#"counter rupa_pool_timeouts_total{dialect="postgresql"}"#;

/// How long these tests wait for a connection.
const WAIT: Duration = Duration::from_millis(20);

/// Opens fake connections, for both kinds of pool.
struct Fakes;

impl r2d2::ManageConnection for Fakes {
    type Connection = Conn;
    type Error = Fake;

    fn connect(&self) -> Result<Conn, Fake> {
        Ok(Conn::default())
    }

    fn is_valid(&self, conn: &mut Conn) -> Result<(), Fake> {
        conn.clean()
    }

    fn has_broken(&self, _: &mut Conn) -> bool {
        false
    }
}

impl Manager for Fakes {
    type Type = HeldConn;
    type Error = Fake;

    async fn create(&self) -> Result<HeldConn, Fake> {
        Ok(HeldConn::new())
    }

    async fn recycle(&self, _: &mut HeldConn, _: &Metrics) -> RecycleResult<Fake> {
        Ok(())
    }
}

crate::r2d2_pool! {
    /// A sync pool, declared as the drivers declare theirs.
    struct SyncPool {
        manager: Fakes,
        dialect: Postgres,
        error: Fake,
    }
}

/// A sync pool of one connection that gives up after [`WAIT`].
fn sync_pool() -> SyncPool {
    let config = PoolConfig::default()
        .max_size(1)
        .acquire_timeout(Some(WAIT));
    let pool = SyncPool::build(Fakes, sync_glue::builder(&config)).expect("a pool");

    assert_eq!(pool.r2d2().max_size(), 1);

    pool
}

/// An async pool of one connection. Without a `timeout` it waits for ever.
fn async_pool(timeout: Option<Duration>) -> Pool<Fakes> {
    Pool::builder(Fakes)
        .max_size(1)
        .wait_timeout(timeout)
        .runtime(Runtime::Tokio1)
        .build()
        .expect("a pool")
}

/// Checks a connection out as the async drivers do.
fn checkout(
    pool: &Pool<Fakes>,
) -> impl Future<Output = Result<crate::pool::Pooled<glue::Checkout<Fakes>>, Fake>> {
    Work::Checkout(DialectId::Postgres).awaited(glue::get(pool, Fake::Pool))
}

#[test]
fn a_sync_checkout_is_timed_until_it_gives_up() {
    let pool = sync_pool();
    let recorded = recorded_during(|| {
        let held = pool.get().expect("a connection");

        assert!(pool.get().is_err());
        drop(held);
    });

    assert_eq!(series(&recorded), [SUCCEEDED, FAILED, TIMED_OUT]);
    assert!(recorded[1].1 >= WAIT.as_secs_f64(), "{recorded:?}");
}

#[test]
fn a_transaction_on_a_pool_checks_out_once() {
    let pool = sync_pool();
    let recorded = recorded_during(|| {
        pool.begin().expect("begun").commit().expect("committed");
    });
    let checkouts: Vec<_> = series(&recorded)
        .into_iter()
        .filter(|series| series.contains("rupa_pool"))
        .collect();

    assert_eq!(checkouts, [SUCCEEDED]);
}

#[test]
fn an_async_checkout_is_timed_until_a_connection_is_free() {
    let pool = async_pool(None);
    let held = now(checkout(&pool)).expect("a connection");
    let recorded = recorded_during(|| {
        let mut waiting = pin!(checkout(&pool));

        assert!(poll(waiting.as_mut()).is_pending());
        thread::sleep(WAIT);
        drop(held);
        assert!(matches!(poll(waiting.as_mut()), Poll::Ready(Ok(_))));
    });

    assert_eq!(series(&recorded), [SUCCEEDED]);
    assert!(recorded[0].1 >= WAIT.as_secs_f64(), "{recorded:?}");
}

#[test]
fn an_async_checkout_counts_a_timeout_apart_from_a_closed_pool() {
    let pool = async_pool(Some(Duration::ZERO));
    let held = now(checkout(&pool)).expect("a connection");
    let timed_out = recorded_during(|| assert!(now(checkout(&pool)).is_err()));

    drop(held);
    pool.close();

    let closed = recorded_during(|| assert!(now(checkout(&pool)).is_err()));

    assert_eq!(series(&timed_out), [FAILED, TIMED_OUT]);
    assert_eq!(series(&closed), [FAILED]);
}

#[test]
fn an_async_checkout_dropped_while_it_waits_is_cancelled() {
    let pool = async_pool(None);
    let _held = now(checkout(&pool)).expect("a connection");
    let recorded = recorded_during(|| {
        let mut waiting = Box::pin(checkout(&pool));

        assert!(poll(waiting.as_mut()).is_pending());
    });

    assert_eq!(series(&recorded), [CANCELLED]);
}

#[test]
fn waiting_for_a_single_shared_connection_is_timed_too() {
    let pool = SingleConnection::new(HeldConn::new());
    let recorded = recorded_during(|| {
        let _held = now(pool.get()).expect("the connection");
        let mut waiting = Box::pin(pool.get());

        assert!(poll(waiting.as_mut()).is_pending());
    });

    assert_eq!(series(&recorded), [SUCCEEDED, CANCELLED]);
}
