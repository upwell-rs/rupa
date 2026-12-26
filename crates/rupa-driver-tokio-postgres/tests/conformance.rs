//! Runs the shared conformance suite against a real Postgres in Docker.

mod common;

use std::time::Duration;

use common::Server;
use rupa::Execute as _;
use rupa::TxError;
use rupa::asynchronous::{Connect as _, TxConnection};
use rupa::{DbConfig, DialectId, PoolConfig, Registry};
use rupa_conformance::{Harness, POSTGRES_DDL};
use rupa_driver_tokio_postgres::{PgDriver, PgError, PgExecutor, PgPool};

struct Pg(PgExecutor);

impl Harness for Pg {
    type Exec = PgExecutor;

    async fn reset(&mut self) {
        self.0.clean().await.expect("clean");
        self.0
            .client()
            .batch_execute(POSTGRES_DDL)
            .await
            .expect("reset schema");
    }

    fn exec(&mut self) -> &mut PgExecutor {
        &mut self.0
    }
}

#[tokio::test]
async fn conformance() {
    let server = Server::start().await;
    let url = server.url.as_str();
    let client = server.client().await;
    let mut h = Pg(PgExecutor::new(client));
    rupa_conformance::run(&mut h).await;
    rupa_conformance::run_transactions(&mut h).await;

    let other = server.client().await;
    let other = PgExecutor::new(other);
    rupa_conformance::run_locks(&h.0, &other).await;
    h.reset().await;
    rupa_conformance::loads_read_one_snapshot(&h.0, &other).await;
    rupa_conformance::lock_waits(&h.0, &other, || {
        tokio::time::sleep(std::time::Duration::from_millis(200))
    })
    .await;
    h.reset().await;
    rupa_conformance::concurrent_read_then_write(&h.0, &other, || {
        tokio::time::sleep(std::time::Duration::from_millis(200))
    })
    .await;

    let victim = server.client().await;
    rupa_conformance::cancelled_lock(&h.0, PgExecutor::new(victim)).await;

    let victim = server.client().await;
    rupa_conformance::cancelled_unlock(PgExecutor::new(victim)).await;
    rupa_conformance::cancelled_tx_control(async || {
        let victim = server.client().await;
        PgExecutor::new(victim)
    })
    .await;
    h.reset().await;
    rupa_conformance::concurrent_owed_rollback(&h.0).await;
    lock_timeout_is_restored_exactly(&h.0, &other).await;
    dropped_tx_marks_the_connection_dirty(&mut h.0).await;
    h.reset().await;
    a_field_mismatch_is_a_variant_of_its_own(&h.0).await;

    observed(&server, &mut h).await;

    let pool = PgPool::connect(&DbConfig::new(url).max_connections(1))
        .await
        .expect("pool");
    rupa_conformance::dropped_pooled_lock(&pool, &other).await;
    rupa_conformance::dropped_pooled_tx_lock(&pool, &other).await;
    rupa_conformance::contended_pooled_try(&pool, &other).await;
    rupa_conformance::cancelled_pooled_begin(&pool).await;
    rupa_conformance::cancelled_pooled_row_lock(&pool, &other).await;

    // Again through the registry: a deadpool pool behind a type-erased `Database`.
    let config = DbConfig::new(url).max_connections(3);
    let db = Registry::new()
        .with(PgDriver)
        .connect(&config)
        .await
        .expect("pool");
    rupa_conformance::run_database(&db, POSTGRES_DDL).await;
    dirty_connections_are_cleaned_on_return(url).await;
}

/// What the executor and its pool report, also of connecting, and of
/// migrations run on a database of their own.
async fn observed(server: &Server, h: &mut Pg) {
    h.reset().await;
    let slow = PgExecutor::new(server.client().await).with_slow_statement(Duration::from_nanos(1));
    rupa_conformance::run_observed(&h.0, &slow).await;

    h.0.client()
        .batch_execute("CREATE DATABASE observed_migration")
        .await
        .expect("create a database");
    let (server_url, _) = server.url.rsplit_once('/').expect("a database name");
    let url = format!("{server_url}/observed_migration");
    let connect = async || {
        let (client, connection) = tokio_postgres::connect(&url, tokio_postgres::NoTls)
            .await
            .expect("connect");

        tokio::spawn(connection);

        PgExecutor::new(client)
    };

    rupa_conformance::run_observed_migration(connect).await;
    rupa_conformance::run_observed_cancelled_migration(connect().await).await;
    rupa_conformance::run_observed_connection(DialectId::Postgres, &server.url, async |url| {
        PgPool::connect_one(&DbConfig::new(url)).await
    })
    .await;
    rupa_conformance::run_observed_checkout(
        &PgPool::connect(&rupa_conformance::impatient_pool_of_one(&server.url))
            .await
            .expect("pool"),
    )
    .await;
    rupa_conformance::run_observed_connection_timeout(DialectId::Postgres, async |url| {
        let pool = PoolConfig::default().acquire_timeout(Some(Duration::from_millis(100)));

        PgPool::connect(&DbConfig::new(url).pool(pool)).await
    })
    .await;
}

/// A pooled connection whose transaction was dropped goes back dirty; the
/// pool rolls it back before handing it out again.
async fn dirty_connections_are_cleaned_on_return(url: &str) {
    use rupa::ExprOps as _;
    use rupa::asynchronous::Pool;
    use rupa::asynchronous::Transactional;
    use rupa_conformance::Note;

    let pool = PgPool::connect(&DbConfig::new(url).pool(PoolConfig::default().max_size(1)))
        .await
        .unwrap();
    {
        let conn = pool.get().await.unwrap();
        drop(conn.begin().await.unwrap());
        assert!(conn.is_dirty());
    }
    let conn = pool.get().await.unwrap();
    assert!(!conn.is_dirty(), "recycling cleaned it");
    assert_eq!(conn.statement_cache().capacity(), 256, "the default");
    drop(conn);

    // `statement_cache_size` bounds each connection's prepared statements.
    let config: DbConfig =
        serde_json::from_value(serde_json::json!({ "url": url, "statement_cache_size": 2 }))
            .unwrap();
    let small = PgPool::connect(&config).await.unwrap();
    let conn = small.get().await.unwrap();
    for n in 1..=4i64 {
        let ids: Vec<i64> = (0..n).collect();
        let q = rupa::core::select::<Note>().filter(Note::ID.in_(ids)).all();
        q.execute(&conn).await.unwrap();
    }

    assert_eq!(
        conn.statement_cache().len(),
        2,
        "least recently used dropped"
    );
    drop(conn);
    let conn = pool.get().await.unwrap();
    let outside = conn.client().batch_execute("SAVEPOINT probe").await;
    assert!(
        outside.is_err(),
        "no transaction is open on the reused connection"
    );
}

/// The async-drop strategy, observed directly: a dropped `PgTx` leaves the
/// executor dirty until the rollback is sent.
async fn dropped_tx_marks_the_connection_dirty(exec: &mut PgExecutor) {
    use rupa::asynchronous::Transactional;

    exec.clean().await.unwrap();
    exec.client().batch_execute(POSTGRES_DDL).await.unwrap();
    assert!(!exec.is_dirty());
    drop(exec.begin().await.unwrap());
    assert!(
        exec.is_dirty(),
        "drop cannot await, so the rollback is owed"
    );
    exec.clean().await.unwrap();
    assert!(!exec.is_dirty());
    // The server agrees: no transaction is open, so SAVEPOINT is refused.
    let outside = exec.client().batch_execute("SAVEPOINT probe").await;
    assert!(outside.is_err(), "the dropped transaction must be closed");
}

fn timed_out<T>(result: Result<T, PgError>) -> bool {
    matches!(result, Err(PgError::Tx(TxError::LockTimeout { .. })))
}

async fn lock_timeout(exec: &PgExecutor) -> String {
    let row = exec
        .client()
        .query_one("SHOW lock_timeout", &[])
        .await
        .expect("shown");

    row.get(0)
}

/// A timed wait sets `lock_timeout` for its own statement only: the
/// session's value (here `5s`) is back afterwards, whether the wait took
/// the key or timed out, at top level and inside a user savepoint. A timed
/// session wait inside an open transaction aborts that transaction, as
/// documented.
async fn lock_timeout_is_restored_exactly(exec: &PgExecutor, other: &PgExecutor) {
    use rupa::asynchronous::Transaction as _;
    use rupa::asynchronous::Transactional as _;
    use rupa::lock::LockNamespace;
    use rupa::lock::asynchronous::{Locking as _, SessionLocking as _};
    use rupa_conformance::deadline::{Deadline, LOCK_DEADLINE};
    use std::time::Duration;

    const NS: LockNamespace = LockNamespace::new("pg-lock-timeout");
    const SHORT: Duration = Duration::from_millis(100);

    let _deadline = Deadline::new("lock_timeout_is_restored_exactly", LOCK_DEADLINE);
    let (free, busy) = (NS.key(0), NS.key(1));
    let held = other.lock_session(busy).await.expect("taken");

    exec.client()
        .batch_execute("SET lock_timeout = '5s'")
        .await
        .unwrap();

    // Top level: taken, then timed out.
    exec.lock_session_with_timeout(free, Duration::from_secs(1))
        .await
        .expect("taken")
        .unlock()
        .await
        .expect("unlocked");
    assert_eq!(lock_timeout(exec).await, "5s", "restored after taking");
    assert!(timed_out(exec.lock_session_with_timeout(busy, SHORT).await));
    assert_eq!(lock_timeout(exec).await, "5s", "restored after a timeout");

    // Inside a user savepoint.
    let tx = exec.begin().await.expect("begun");
    let savepoint = tx.begin().await.expect("savepoint");

    savepoint
        .lock_with_timeout(free, Duration::from_secs(1))
        .await
        .expect("taken");
    assert_eq!(
        lock_timeout(exec).await,
        "5s",
        "restored inside the savepoint"
    );
    assert!(timed_out(savepoint.lock_with_timeout(busy, SHORT).await));
    assert_eq!(
        lock_timeout(exec).await,
        "5s",
        "a timeout keeps the savepoint usable"
    );
    savepoint.commit().await.expect("released");
    tx.commit().await.expect("committed");
    assert_eq!(lock_timeout(exec).await, "5s");

    // A timed session wait inside an open transaction aborts it.
    let tx = exec.begin().await.expect("begun");

    assert!(timed_out(exec.lock_session_with_timeout(busy, SHORT).await));

    let aborted = exec
        .client()
        .batch_execute("SELECT 1")
        .await
        .expect_err("the transaction is aborted");

    assert_eq!(
        aborted.code(),
        Some(&tokio_postgres::error::SqlState::IN_FAILED_SQL_TRANSACTION)
    );
    tx.rollback().await.expect("rolled back");
    assert!(!exec.is_dirty(), "a known failure poisons nothing");
    assert_eq!(lock_timeout(exec).await, "5s");

    held.unlock().await.expect("unlocked");
    exec.client()
        .batch_execute("SET lock_timeout = DEFAULT")
        .await
        .unwrap();
}

/// A composite whose Rust type declares other fields than its type in the
/// database, itself or nested, is [`PgError::Fields`] when it is bound:
/// matched without a downcast, and nothing is sent.
async fn a_field_mismatch_is_a_variant_of_its_own(exec: &PgExecutor) {
    use rupa::raw;
    use rupa_conformance::composite_fixture::{Pin, Point, SwappedPoint};

    let swapped = raw()
        .sql("SELECT CAST(")
        .bind(SwappedPoint {
            y: Some(2),
            x: Some(1),
        })
        .sql(r#" AS "Composite Types".point)"#)
        .rows::<Vec<SwappedPoint>>()
        .execute(exec)
        .await;
    let nested = raw()
        .sql("SELECT CAST(")
        .bind(Pin {
            at: Some(Point::at(1, 2)),
        })
        .sql(r#" AS "Composite Types".pin)"#)
        .rows::<Vec<Pin>>()
        .execute(exec)
        .await;

    for (case, written) in [("swapped", swapped.map(drop)), ("nested", nested.map(drop))] {
        assert!(
            matches!(written, Err(PgError::Fields(_))),
            "{case}: a field mismatch is a variant of its own: {written:?}"
        );
    }
}
