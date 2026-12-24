//! The conformance suite against a real MySQL 8 in Docker: on one executor,
//! then through the registry's pooled `Database`.

mod common;

use std::time::Duration;

use common::MySqlServer;
use rupa::asynchronous::{Transactional, TxConnection};
use rupa::prelude::*;
use rupa::{DbConfig, MySqlOptions, Registry};
use rupa_conformance::scripts::{MYSQL_SCRIPT, REFUSED_MYSQL_SCRIPTS, check_script};
use rupa_conformance::{Harness, MYSQL_DDL, NewSetting, Setting};
use rupa_driver_sqlx::SqlxError;
use rupa_driver_sqlx::mysql::{MySqlDriver, MySqlExecutor, MySqlPool};

struct My(MySqlExecutor);

impl Harness for My {
    type Exec = MySqlExecutor;

    async fn reset(&mut self) {
        self.0.script(MYSQL_DDL).await.expect("reset schema");
    }

    fn exec(&mut self) -> &mut MySqlExecutor {
        &mut self.0
    }
}

#[tokio::test]
async fn conformance() {
    let server = MySqlServer::start().await;
    let url = server.url.as_str();
    let mut h = My(server.connect().await);
    rupa_conformance::run(&mut h).await;
    rupa_conformance::run_transactions(&mut h).await;

    let other = server.connect().await;
    rupa_conformance::run_locks(&h.0, &other).await;
    h.reset().await;
    rupa_conformance::loads_read_one_snapshot(&h.0, &other).await;
    h.0.script("SET SESSION TRANSACTION ISOLATION LEVEL READ COMMITTED")
        .await
        .expect("read committed");
    h.reset().await;
    rupa_conformance::loads_read_one_snapshot(&h.0, &other).await;
    h.0.script("SET SESSION TRANSACTION ISOLATION LEVEL REPEATABLE READ")
        .await
        .expect("repeatable read");
    rupa_conformance::lock_waits(&h.0, &other, || {
        tokio::time::sleep(std::time::Duration::from_millis(200))
    })
    .await;
    h.reset().await;
    rupa_conformance::concurrent_read_then_write(&h.0, &other, || {
        tokio::time::sleep(std::time::Duration::from_millis(200))
    })
    .await;

    let victim = server.connect().await;
    rupa_conformance::cancelled_lock(&h.0, victim).await;

    let victim = server.connect().await;
    rupa_conformance::cancelled_unlock(victim).await;
    rupa_conformance::cancelled_tx_control(async || server.connect().await).await;
    h.reset().await;
    rupa_conformance::concurrent_owed_rollback(&h.0).await;
    observed(&server, &mut h).await;
    scripts_split_like_the_mysql_client(&h.0).await;
    dropped_tx_marks_the_connection_dirty(&mut h.0).await;
    unchanged_rows_count_as_found(&h.0).await;

    let pool = MySqlPool::connect(&DbConfig::new(url).max_connections(1))
        .await
        .expect("pool");
    rupa_conformance::dropped_pooled_lock(&pool, &other).await;
    rupa_conformance::dropped_pooled_tx_lock(&pool, &other).await;
    rupa_conformance::contended_pooled_try(&pool, &other).await;
    rupa_conformance::cancelled_pooled_begin(&pool).await;
    rupa_conformance::cancelled_pooled_row_lock(&pool, &other).await;

    let config = DbConfig::new(url)
        .max_connections(3)
        .driver(rupa::DriverConfig::SqlxMySql(
            MySqlOptions::default()
                .statement_cache_size(Some(64))
                .init(vec![
                    "SET SESSION sql_mode = CONCAT(@@sql_mode, ',STRICT_ALL_TABLES')".into(),
                ]),
        ));
    let db = Registry::new()
        .with(MySqlDriver::new())
        .connect(&config)
        .await
        .expect("pool");
    rupa_conformance::run_database(&db, MYSQL_DDL).await;
}

/// Quoted and commented semicolons and `DELIMITER` routine bodies run as
/// written; a script that cannot be split sends nothing.
async fn scripts_split_like_the_mysql_client(exec: &MySqlExecutor) {
    exec.script(MYSQL_DDL).await.expect("reset schema");
    exec.script(MYSQL_SCRIPT).await.expect("the script splits");
    check_script(exec).await;

    for (sql, refusal) in REFUSED_MYSQL_SCRIPTS {
        let error = exec.script(sql).await.expect_err("refused");

        assert!(
            matches!(error, SqlxError::Script(e) if e == refusal),
            "{sql}: {error}"
        );
    }

    check_script(exec).await;
}

/// What the executor reports, and nothing of a migration run on a database of
/// its own.
async fn observed(server: &MySqlServer, h: &mut My) {
    h.reset().await;
    let slow = server
        .connect()
        .await
        .with_slow_statement(Duration::from_nanos(1));
    rupa_conformance::run_observed(&h.0, &slow).await;

    h.0.script("CREATE DATABASE observed_migration")
        .await
        .expect("create a database");
    let (server_url, _) = server.url.rsplit_once('/').expect("a database name");
    let mut session = MySqlExecutor::connect(&format!("{server_url}/observed_migration"))
        .await
        .expect("connect");
    rupa_conformance::run_observed_migration(&mut session).await;
}

async fn dropped_tx_marks_the_connection_dirty(exec: &mut MySqlExecutor) {
    exec.script(MYSQL_DDL).await.unwrap();
    drop(exec.begin().await.unwrap());
    assert!(
        exec.is_dirty(),
        "drop cannot await, so the rollback is owed"
    );
    exec.clean().await.unwrap();
    assert!(!exec.is_dirty());
    // No transaction is open: a savepoint can't be released.
    exec.script("SAVEPOINT probe").await.unwrap();
    assert!(
        exec.script("ROLLBACK TO SAVEPOINT probe").await.is_err(),
        "outside a transaction, MySQL drops savepoints at once"
    );
}

/// rupa's MySQL counts rely on `CLIENT_FOUND_ROWS`: an existing row left as
/// it was counts 1, as on PostgreSQL. This connection comes from
/// `connect(url)`, which relies on sqlx's default; the pool sets the flag
/// explicitly.
async fn unchanged_rows_count_as_found(exec: &MySqlExecutor) {
    let row = NewSetting::new("prod", "theme", "dark");
    let value = String::from("dark");
    exec.script(MYSQL_DDL).await.expect("reset schema");
    insert::<Setting>()
        .value(&row)
        .affected()
        .execute(exec)
        .await
        .expect("insert");

    let unchanged = update::<Setting>()
        .set(Setting::VALUE, &value)
        .filter(Setting::KEY.eq("theme"))
        .affected()
        .execute(exec)
        .await
        .expect("update to the same value");
    let skipped = insert::<Setting>()
        .value(&row)
        .on_conflict((Setting::STACK, Setting::KEY))
        .do_nothing()
        .affected()
        .execute(exec)
        .await
        .expect("upsert that keeps the row");

    assert_eq!(unchanged, 1, "an unchanged row counts as found");
    assert_eq!(skipped, 1, "do_nothing leaves the row and counts it");
}
