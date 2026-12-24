//! The conformance suite on SQLite in memory (no Docker): on one executor,
//! then through a pooled, type-erased `Database`.

use std::time::Duration;

use rupa::Execute as _;
use rupa::asynchronous::{Transactional, TxConnection};
use rupa::{DbConfig, DriverConfig, PoolConfig, Registry, SqliteOptions};
use rupa_conformance::{Harness, SQLITE_ATTACH, SQLITE_DDL};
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

/// What the executor reports, and nothing of a migration run on a database of
/// its own.
async fn observed(h: &mut Sqlite) {
    h.reset().await;
    let slow = SqliteExecutor::connect("sqlite::memory:")
        .await
        .expect("connect")
        .with_slow_statement(Duration::from_nanos(1));
    rupa_conformance::run_observed(&h.0, &slow).await;

    let mut session = SqliteExecutor::connect("sqlite::memory:")
        .await
        .expect("connect");
    rupa_conformance::run_observed_migration(&mut session).await;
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
    use rupa_conformance::{NewNote, Note};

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
    use rupa_conformance::Note;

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

/// Read-then-write transactions on two connections to one SQLite file, in
/// both journal modes. Begun deferred, the second write fails with
/// `SQLITE_BUSY` at once, whatever the busy timeout; begun with write intent
/// (`BEGIN IMMEDIATE`), the second transaction waits and both commit.
mod write_intent {
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    use rupa::Execute as _;
    use rupa::asynchronous::Transaction;
    use rupa::core::asynchronous::Executor;
    use rupa::core::{insert, select};
    use rupa_conformance::{NewNote, Note, SQLITE_DDL};
    use rupa_driver_sqlx::SqlxError;
    use rupa_driver_sqlx::sqlite::SqliteExecutor;

    use super::Transactional;

    const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

    const JOURNAL_MODES: [&str; 2] = ["DELETE", "WAL"];

    /// A main database file and the `conformance` one attached to it, both
    /// removed with their journals when the test ends. (sqlx opens
    /// `sqlite::memory:` in shared-cache mode, so the main database is a
    /// file too.)
    struct TempDb {
        main: PathBuf,
        attached: PathBuf,
    }

    impl TempDb {
        fn new(name: &str) -> Self {
            let path = |suffix: &str| {
                std::env::temp_dir().join(format!(
                    "rupa-sqlx-write-intent-{name}-{}{suffix}.db",
                    std::process::id()
                ))
            };
            let db = Self {
                main: path(""),
                attached: path("-conformance"),
            };

            db.remove();
            db
        }

        /// A connection with the `conformance` file attached in
        /// `journal_mode`, waiting up to [`BUSY_TIMEOUT`] for locks.
        async fn connect(&self, journal_mode: &str) -> SqliteExecutor {
            let slashed = |path: &PathBuf| path.display().to_string().replace('\\', "/");
            let exec =
                SqliteExecutor::connect(&format!("sqlite://{}?mode=rwc", slashed(&self.main)))
                    .await
                    .expect("connect");

            exec.script(&format!(
                "PRAGMA busy_timeout = {}; ATTACH DATABASE '{}' AS conformance; PRAGMA conformance.journal_mode = {journal_mode};",
                BUSY_TIMEOUT.as_millis(),
                slashed(&self.attached)
            ))
            .await
            .expect("attach");
            exec
        }

        /// Two connections to the file, with the conformance tables created.
        async fn pair(&self, journal_mode: &str) -> (SqliteExecutor, SqliteExecutor) {
            let a = self.connect(journal_mode).await;

            a.script(SQLITE_DDL).await.expect("schema");

            (a, self.connect(journal_mode).await)
        }

        fn remove(&self) {
            for path in [&self.main, &self.attached] {
                for suffix in ["", "-journal", "-wal", "-shm"] {
                    let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
                }
            }
        }
    }

    impl Drop for TempDb {
        fn drop(&mut self) {
            self.remove();
        }
    }

    async fn read_notes<E: Executor>(e: &E) -> Result<Vec<Note>, E::Error> {
        select::<Note>().all().execute(e).await
    }

    async fn add_note<E: Executor>(e: &E, title: &str) -> Result<u64, E::Error> {
        let note = NewNote {
            title: title.into(),
            pinned: false,
        };

        insert::<Note>().value(&note).affected().execute(e).await
    }

    /// Whether SQLite answered with its primary result code 5 (`SQLITE_BUSY`),
    /// which sqlx reports as the extended code in text.
    fn is_busy(error: &SqlxError) -> bool {
        let SqlxError::Db(sqlx::Error::Database(db)) = error else {
            return false;
        };

        db.code()
            .and_then(|code| code.parse::<i32>().ok())
            .is_some_and(|code| code & 0xff == 5)
    }

    #[tokio::test]
    async fn deferred_read_then_write_fails_busy_without_waiting() {
        for mode in JOURNAL_MODES {
            let db = TempDb::new(&format!("deferred-{mode}"));
            let (a, b) = db.pair(mode).await;
            let first = a.begin().await.expect("the first transaction begins");
            let second = b.begin().await.expect("the second transaction begins");

            read_notes(&first).await.expect("the first reads");
            read_notes(&second).await.expect("the second reads");
            add_note(&first, "first")
                .await
                .expect("the first write takes the lock");

            let started = Instant::now();
            let error = add_note(&second, "second")
                .await
                .expect_err("the second write is refused");

            assert!(is_busy(&error), "{mode}: SQLITE_BUSY, got {error:?}");
            assert!(
                started.elapsed() < BUSY_TIMEOUT,
                "{mode}: refused without waiting for the busy timeout"
            );

            second.rollback().await.expect("the second rolls back");
            first.commit().await.expect("the first commits");

            assert_eq!(read_notes(&a).await.expect("select").len(), 1, "{mode}");
        }
    }

    #[tokio::test]
    async fn write_intent_read_then_write_waits_and_commits() {
        for mode in JOURNAL_MODES {
            let db = TempDb::new(&format!("immediate-{mode}"));
            let (a, b) = db.pair(mode).await;

            rupa_conformance::concurrent_read_then_write(&a, &b, || {
                tokio::time::sleep(Duration::from_millis(200))
            })
            .await;
        }
    }
}
