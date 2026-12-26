//! Read-then-write transactions on two connections to one SQLite file, in
//! both journal modes. Begun deferred, the second write fails with
//! `SQLITE_BUSY` at once, whatever the busy timeout; begun with write intent
//! (`BEGIN IMMEDIATE`), the second transaction waits and both commit.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use rupa::prelude::*;
use rupa::sync::Executor;
use rupa_conformance::{NewNote, Note, SQLITE_DDL};
use rupa_driver_rusqlite::{SqliteError, SqliteExecutor};

const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

const JOURNAL_MODES: [&str; 2] = ["DELETE", "WAL"];

/// The attached `conformance` database file, removed with its journals when
/// the test ends.
struct TempDb(PathBuf);

impl TempDb {
    fn new(name: &str) -> Self {
        let db = Self(std::env::temp_dir().join(format!(
            "rupa-write-intent-{name}-{}.db",
            std::process::id()
        )));

        db.remove();
        db
    }

    /// A connection with the file attached as `conformance` in
    /// `journal_mode`, waiting up to [`BUSY_TIMEOUT`] for locks.
    fn connect(&self, journal_mode: &str) -> SqliteExecutor {
        let mut exec = SqliteExecutor::open_in_memory().expect("open");
        let conn = exec.connection();

        conn.busy_timeout(BUSY_TIMEOUT).expect("busy timeout");
        conn.execute_batch(&format!(
            "ATTACH DATABASE '{}' AS conformance; PRAGMA conformance.journal_mode = {journal_mode};",
            self.0.display()
        ))
        .expect("attach");
        exec
    }

    /// Two connections to the file, with the conformance tables created.
    fn pair(&self, journal_mode: &str) -> (SqliteExecutor, SqliteExecutor) {
        let mut a = self.connect(journal_mode);

        a.connection().execute_batch(SQLITE_DDL).expect("schema");

        (a, self.connect(journal_mode))
    }

    fn remove(&self) {
        for suffix in ["", "-journal", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", self.0.display()));
        }
    }
}

impl Drop for TempDb {
    fn drop(&mut self) {
        self.remove();
    }
}

fn read_notes<E: Executor>(e: &E) -> Result<Vec<Note>, E::Error> {
    select::<Note>().all().execute(e)
}

fn add_note<E: Executor>(e: &E, title: &str) -> Result<u64, E::Error> {
    let note = NewNote {
        title: title.into(),
        pinned: false,
    };

    insert::<Note>().values(&note).affected().execute(e)
}

fn is_busy(error: &SqliteError) -> bool {
    matches!(
        error,
        SqliteError::Db(rusqlite::Error::SqliteFailure(e, _))
            if e.code == rusqlite::ErrorCode::DatabaseBusy
    )
}

#[test]
fn deferred_read_then_write_fails_busy_without_waiting() {
    for mode in JOURNAL_MODES {
        let db = TempDb::new(&format!("deferred-{mode}"));
        let (a, b) = db.pair(mode);
        let first = a.begin().expect("the first transaction begins");
        let second = b.begin().expect("the second transaction begins");

        read_notes(&first).expect("the first reads");
        read_notes(&second).expect("the second reads");
        add_note(&first, "first").expect("the first write takes the lock");

        let started = Instant::now();
        let error = add_note(&second, "second").expect_err("the second write is refused");

        assert!(is_busy(&error), "{mode}: SQLITE_BUSY, got {error:?}");
        assert!(
            started.elapsed() < BUSY_TIMEOUT,
            "{mode}: refused without waiting for the busy timeout"
        );

        second.rollback().expect("the second rolls back");
        first.commit().expect("the first commits");

        assert_eq!(read_notes(&a).expect("select").len(), 1, "{mode}");
    }
}

#[test]
fn write_intent_read_then_write_waits_and_commits() {
    for mode in JOURNAL_MODES {
        let db = TempDb::new(&format!("immediate-{mode}"));
        let (a, b) = db.pair(mode);

        rupa_conformance::concurrent_read_then_write_sync(&a, &b);
    }
}
