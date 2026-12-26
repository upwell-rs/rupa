//! The conformance suite on SQLite in memory (no Docker): on one executor,
//! then through a pooled, type-erased `Database`.

#[path = "../common/mod.rs"]
mod common;
mod write_intent;

use std::time::Duration;

use rupa::Execute as _;
use rupa::asynchronous::{Transactional, TxConnection};
use rupa::{DbConfig, DialectId, DriverConfig, PoolConfig, Registry, SqliteOptions};
use rupa_conformance::{Harness, Note, SQLITE_ATTACH, SQLITE_DDL};
use rupa_driver_sqlx::sqlite::{SqliteDriver, SqliteExecutor, SqliteManager, SqlitePool};

struct Sqlite(SqliteExecutor);

impl Harness for Sqlite {
    type Exec = SqliteExecutor;

    async fn reset(&mut self) {
        self.0.script(SQLITE_DDL).await.expect("reset schema");
    }

    fn exec(&mut self) -> &mut SqliteExecutor {
        &mut self.0
    }
}

#[tokio::test]
async fn conformance() {
    let exec = SqliteExecutor::connect("sqlite::memory:").await.unwrap();
    exec.script(SQLITE_ATTACH).await.unwrap();
    let mut h = Sqlite(exec);
    rupa_conformance::run(&mut h).await;
    rupa_conformance::run_transactions(&mut h).await;
    rupa_conformance::run_locks(&h.0, &h.0).await;
    observed(&mut h).await;

    // Through a pool behind `Database`; the in-memory database gets one
    // connection, which attaches the conformance schema when opened.
    let manager = SqliteManager::from_config(&DbConfig::new("sqlite::memory:"))
        .unwrap()
        .init([SQLITE_ATTACH.to_owned()]);
    let pool = SqlitePool::new(manager, &PoolConfig::default())
        .await
        .unwrap();
    assert_eq!(
        pool.deadpool().status().max_size,
        1,
        "one in-memory database"
    );
    rupa_conformance::run_database(&rupa::Database::new(pool), SQLITE_DDL).await;
}

/// What the executor and its pool report, also of connecting, and of
/// migrations run on a database of their own.
async fn observed(h: &mut Sqlite) {
    h.reset().await;
    let slow = SqliteExecutor::connect("sqlite::memory:")
        .await
        .expect("connect")
        .with_slow_statement(Duration::from_nanos(1));
    rupa_conformance::run_observed(&h.0, &slow).await;
    rupa_conformance::run_observed_script(&h.0, async |sql: &str| h.0.script(sql).await).await;

    let connect = async || {
        SqliteExecutor::connect("sqlite::memory:")
            .await
            .expect("connect")
    };
    rupa_conformance::run_observed_migration(connect).await;
    rupa_conformance::run_observed_cancelled_migration(connect().await).await;
    common::observed_connections::<sqlx::Sqlite>(DialectId::Sqlite, "sqlite::memory:").await;
    observed_init().await;
}

/// What opening a pool with init statements reports, and that they ran.
async fn observed_init() {
    let manager = SqliteManager::from_config(&DbConfig::new("sqlite::memory:"))
        .expect("a manager")
        .init([SQLITE_ATTACH.to_owned(), SQLITE_DDL.to_owned()]);

    let pool = rupa_conformance::run_observed_initialized_connection(async || {
        SqlitePool::new(manager, &PoolConfig::default()).await
    })
    .await;
    let found = rupa::core::select::<Note>().exists().execute(&pool).await;

    assert!(
        !found.expect("the init statements created the table"),
        "a new table is empty"
    );
}

/// On a file, a pooled transaction cancelled while it holds the write lock
/// closes its connection, so another connection writes at once (with no
/// busy timeout, it would fail with `SQLITE_BUSY` otherwise).
#[tokio::test]
async fn a_cancelled_pooled_transaction_releases_the_write_lock() {
    let dir = std::env::temp_dir().join(format!("rupa-sqlx-cancel-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let main = dir.join("app.db");
    let attached = dir.join("conformance.db");
    let _ = std::fs::remove_file(&main);
    let _ = std::fs::remove_file(&attached);
    let url = format!("sqlite://{}", main.display()).replace('\\', "/");
    let attach = format!(
        "ATTACH DATABASE '{}' AS conformance;",
        attached.display().to_string().replace('\\', "/")
    );

    let other = SqliteExecutor::connect(&format!("{url}?mode=rwc"))
        .await
        .unwrap();
    other.script(&attach).await.unwrap();
    other.script(SQLITE_DDL).await.unwrap();
    let manager = SqliteManager::from_config(&DbConfig::new(&url))
        .unwrap()
        .init([attach]);
    let pool = SqlitePool::new(manager, &PoolConfig::default())
        .await
        .unwrap();

    rupa_conformance::cancelled_pooled_row_lock(&pool, &other).await;

    drop(pool);
    drop(other);
    let _ = std::fs::remove_dir_all(&dir);
}

/// In memory, the pool's one connection is the database: a dropped
/// transaction leaves it in the pool, rolled back on its next checkout.
#[tokio::test]
async fn an_in_memory_pool_keeps_its_connection_after_a_dropped_transaction() {
    use rupa::ExprOps as _;
    use rupa::asynchronous::Pool;
    use rupa_conformance::NewNote;

    let manager = SqliteManager::from_config(&DbConfig::new("sqlite::memory:"))
        .unwrap()
        .init([SQLITE_ATTACH.to_owned(), SQLITE_DDL.to_owned()]);
    let pool = SqlitePool::new(manager, &PoolConfig::default())
        .await
        .unwrap();
    let note = NewNote {
        title: "kept".into(),
        pinned: false,
    };

    rupa::core::insert::<Note>()
        .value(&note)
        .affected()
        .execute(&pool)
        .await
        .unwrap();

    let tx = pool.begin().await.unwrap();
    rupa::core::delete::<Note>()
        .filter(Note::TITLE.eq("kept"))
        .affected()
        .execute(&tx)
        .await
        .unwrap();
    drop(tx);

    assert_eq!(
        pool.status().size,
        1,
        "kept: closing would lose the database"
    );

    let kept = rupa::core::select::<Note>()
        .filter(Note::TITLE.eq("kept"))
        .exists()
        .execute(&pool)
        .await
        .unwrap();

    assert!(
        kept,
        "the dropped delete was rolled back, the table survived"
    );
}

#[tokio::test]
async fn dropped_tx_marks_the_connection_dirty() {
    let exec = SqliteExecutor::connect("sqlite::memory:").await.unwrap();
    drop(exec.begin().await.unwrap());
    assert!(
        exec.is_dirty(),
        "drop cannot await, so the rollback is owed"
    );
    exec.clean().await.unwrap();
    assert!(!exec.is_dirty());
    // SQLite agrees: no transaction is open, so COMMIT is refused.
    assert!(exec.script("COMMIT").await.is_err());
}

#[tokio::test]
async fn registry_builds_a_pool_from_config() {
    let dir = std::env::temp_dir().join(format!("rupa-sqlx-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("app.db");
    let _ = std::fs::remove_file(&file);
    let url = format!("sqlite://{}", file.display()).replace('\\', "/");

    let config: DbConfig = serde_json::from_value(serde_json::json!({
        "url": url,
        "driver": "sqlx-sqlite",
        "journal_mode": "wal",
        "statement_cache_size": 4,
        "pool": { "max_size": 2 },
    }))
    .unwrap();
    let registry = Registry::new().with(SqliteDriver::new());
    assert_eq!(registry.resolve(&config).unwrap().name(), "sqlx-sqlite");
    let db = registry.connect(&config).await.unwrap();
    assert_eq!(db.status().max_size, 2);
    assert!(file.exists(), "rwc mode creates the file");
    drop(db);

    // A `sqlite` config (the rusqlite driver's name) is served by this one
    // when rusqlite isn't registered: same database, same options.
    let config = DbConfig::new(&url).driver(DriverConfig::Sqlite(SqliteOptions::default()));
    assert_eq!(registry.resolve(&config).unwrap().name(), "sqlx-sqlite");

    // Read-only on a missing file fails at connect.
    let missing = format!("sqlite://{}/missing.db?mode=ro", dir.display()).replace('\\', "/");
    assert!(registry.connect(&DbConfig::new(missing)).await.is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn every_journal_mode_is_one_sqlx_knows() {
    use rupa::JournalMode;

    for mode in [
        JournalMode::Delete,
        JournalMode::Truncate,
        JournalMode::Persist,
        JournalMode::Memory,
        JournalMode::Wal,
        JournalMode::Off,
    ] {
        let config =
            DbConfig::new("sqlite::memory:").driver(SqliteOptions::default().journal_mode(mode));

        assert!(SqliteManager::from_config(&config).is_ok(), "{mode:?}");
    }
}

#[tokio::test]
async fn statement_cache_size_is_configurable() {
    use rupa::ExprOps as _;
    use rupa::asynchronous::Pool;

    let config: DbConfig = serde_json::from_value(serde_json::json!({
        "url": "sqlite::memory:",
        "statement_cache_size": 2,
    }))
    .unwrap();
    let manager = SqliteManager::from_config(&config)
        .unwrap()
        .init([SQLITE_ATTACH.to_owned(), SQLITE_DDL.to_owned()]);
    let pool = SqlitePool::new(manager, &config.pool).await.unwrap();
    let mut conn = pool.get().await.unwrap();
    for n in 1..=4i64 {
        let ids: Vec<i64> = (0..n).collect();
        let q = rupa::core::select::<Note>().filter(Note::ID.in_(ids)).all();
        q.execute(&conn).await.unwrap();
    }

    assert_eq!(conn.cached_statements(), 2, "least recently used dropped");
}
