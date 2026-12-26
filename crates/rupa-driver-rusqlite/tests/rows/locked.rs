//! A statement held at a lock on a database file, for the busy contract.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use rupa::prelude::*;
use rupa_conformance::{Note, SyncPause};
use rupa_driver_rusqlite::SqliteExecutor;
use rusqlite::Connection;

/// Set by [`waiting`] once a statement waits for a lock, cleared by
/// [`Locked::hold`].
static WAITING: AtomicBool = AtomicBool::new(false);

/// A busy handler that records the wait and retries every millisecond,
/// until the lock is released (or the case's deadline ends the process).
pub fn waiting(_attempts: i32) -> bool {
    WAITING.store(true, Ordering::SeqCst);
    thread::sleep(Duration::from_millis(1));

    true
}

/// A statement SQLite holds at the exclusive lock another connection keeps
/// on the `conformance` file.
pub struct Locked(pub Mutex<Connection>);

impl SyncPause<SqliteExecutor> for Locked {
    fn hold(&self) {
        WAITING.store(false, Ordering::SeqCst);
        self.0
            .lock()
            .expect("the holder")
            .execute_batch("BEGIN EXCLUSIVE")
            .expect("locked");
    }

    fn statement(&self, exec: &SqliteExecutor) {
        select::<Note>()
            .all()
            .execute(exec)
            .expect("reads once the lock is released");
    }

    fn wait_until_paused(&self) {
        while !WAITING.load(Ordering::SeqCst) {
            thread::yield_now();
        }
    }

    fn release(&self) {
        self.0
            .lock()
            .expect("the holder")
            .execute_batch("COMMIT")
            .expect("released");
    }
}

/// The `conformance` database file, removed with its journal when the test
/// ends.
pub struct TempDb(pub PathBuf);

impl TempDb {
    pub fn remove(&self) {
        for suffix in ["", "-journal"] {
            // A file that was never created has nothing to remove.
            let _ = std::fs::remove_file(format!("{}{suffix}", self.0.display()));
        }
    }
}

impl Drop for TempDb {
    fn drop(&mut self) {
        self.remove();
    }
}
