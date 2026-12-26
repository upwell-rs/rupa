//! Read-then-write transactions on two connections to one SQLite file, in
//! both journal modes. Begun deferred, the second write fails with
//! `SQLITE_BUSY` at once, whatever the busy timeout; begun with write intent
//! (`BEGIN IMMEDIATE`), the second transaction waits and both commit.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use rupa::Execute as _;
use rupa::asynchronous::{Transaction, Transactional};
use rupa::core::asynchronous::Executor;
use rupa::core::{insert, select};
use rupa_conformance::{NewNote, Note, SQLITE_DDL};
use rupa_driver_sqlx::SqlxError;
use rupa_driver_sqlx::sqlite::SqliteExecutor;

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
        let exec = SqliteExecutor::connect(&format!("sqlite://{}?mode=rwc", slashed(&self.main)))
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

    insert::<Note>().values(&note).affected().execute(e).await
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
