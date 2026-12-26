//! The shared conformance suite on a real SQLite (in memory; no Docker).

use std::time::Duration;

use rupa::sync::{Connect as _, TxConnection};
use rupa::{DbConfig, DialectId};
use rupa_conformance::{Blocking, Harness, SQLITE_ATTACH, SQLITE_DDL};
use rupa_driver_rusqlite::{SqliteExecutor, SqlitePool};

struct Sqlite(Blocking<SqliteExecutor>);

impl Harness for Sqlite {
    type Exec = Blocking<SqliteExecutor>;

    async fn reset(&mut self) {
        self.0.0.clean().expect("clean");
        self.0
            .0
            .connection()
            .execute_batch(SQLITE_DDL)
            .expect("reset schema");
    }

    fn exec(&mut self) -> &mut Blocking<SqliteExecutor> {
        &mut self.0
    }
}

#[test]
fn conformance() {
    let mut exec = SqliteExecutor::open_in_memory().unwrap();
    exec.connection().execute_batch(SQLITE_ATTACH).unwrap();
    let mut h = Sqlite(Blocking(exec));
    pollster::block_on(rupa_conformance::run(&mut h));
    pollster::block_on(rupa_conformance::run_transactions(&mut h));
    pollster::block_on(rupa_conformance::run_locks(&h.0, &h.0));

    pollster::block_on(h.reset());
    let slow = SqliteExecutor::open_in_memory()
        .expect("open")
        .with_slow_statement(Duration::from_nanos(1));
    rupa_conformance::run_observed_sync(&h.0.0, &slow);
    rupa_conformance::run_observed_migration_sync(|| {
        SqliteExecutor::open_in_memory().expect("open")
    });
    rupa_conformance::run_observed_connection_sync(
        DialectId::Sqlite,
        ":memory:",
        SqliteExecutor::open,
    );
    rupa_conformance::run_observed_connection_sync(DialectId::Sqlite, "sqlite::memory:", |url| {
        SqlitePool::connect_one(&DbConfig::new(url))
    });
    rupa_conformance::run_observed_checkout_sync(
        &SqlitePool::connect(&rupa_conformance::impatient_pool_of_one("sqlite::memory:"))
            .expect("pool"),
    );
}
