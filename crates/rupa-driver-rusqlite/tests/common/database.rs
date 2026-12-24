//! A SQLite database with the conformance tables. Included with `#[path]` by
//! the tests that use it, so that the others have no unused code.

use rupa_conformance::{SQLITE_ATTACH, SQLITE_DDL};
use rupa_driver_rusqlite::SqliteExecutor;

/// An executor on a new database in memory with the conformance tables,
/// empty.
pub fn database() -> SqliteExecutor {
    let mut exec = SqliteExecutor::open_in_memory().expect("open");

    exec.connection()
        .execute_batch(SQLITE_ATTACH)
        .expect("attach");
    exec.connection().execute_batch(SQLITE_DDL).expect("schema");

    exec
}
