//! Statements whose text is made at run time (`raw().ident(..)`,
//! `raw().sql_unchecked(..)`) are prepared for one call: SQLite is left with
//! no prepared statement of theirs, buffered, streamed, dropped early or
//! failed. Static statements stay in the statement cache.

mod common;

use common::Count;
use rupa::{Execute as _, raw};
use rupa_driver_rusqlite::SqliteExecutor;

/// The prepared statements the connection has not finalized: the ones its
/// statement cache keeps, and any a running statement holds.
fn open_statements(exec: &mut SqliteExecutor) -> usize {
    let conn = exec.connection();
    let mut count = 0;

    // SAFETY: the handle is the live connection `conn` borrows, and
    // `sqlite3_next_stmt` only reads its list of statements.
    unsafe {
        let db = conn.handle();
        let mut stmt = rusqlite::ffi::sqlite3_next_stmt(db, std::ptr::null_mut());
        while !stmt.is_null() {
            count += 1;
            stmt = rusqlite::ffi::sqlite3_next_stmt(db, stmt);
        }
    }

    count
}

fn executor() -> SqliteExecutor {
    let mut exec = SqliteExecutor::open_in_memory().expect("open");

    exec.connection()
        .execute_batch(
            "CREATE TABLE notes (id INTEGER PRIMARY KEY); INSERT INTO notes VALUES (1), (2), (3);",
        )
        .expect("schema");

    exec
}

/// The statement cache keeps a static statement, which is what the counts
/// below are measured against.
#[test]
fn a_static_statement_is_kept() {
    let mut exec = executor();
    let before = open_statements(&mut exec);

    raw()
        .sql("SELECT id FROM notes")
        .rows::<Vec<Count>>()
        .execute(&exec)
        .expect("reads");

    assert_eq!(open_statements(&mut exec), before + 1);
}

#[test]
fn a_buffered_run_time_statement_is_not_kept() {
    let mut exec = executor();
    let before = open_statements(&mut exec);

    for table in ["notes", "notes", "notes"] {
        let rows = raw()
            .sql("SELECT id FROM ")
            .ident(table)
            .rows::<Vec<Count>>()
            .execute(&exec)
            .expect("reads");

        assert_eq!(rows.len(), 3);
    }

    let affected = raw()
        .sql("DELETE FROM ")
        .ident("notes")
        .sql_unchecked(" WHERE id = 1")
        .affected()
        .execute(&exec)
        .expect("deletes");

    assert_eq!(affected, 1);
    assert_eq!(open_statements(&mut exec), before);
}

#[test]
fn a_failed_run_time_statement_is_not_kept() {
    let mut exec = executor();
    let before = open_statements(&mut exec);

    raw()
        .sql("SELECT id FROM ")
        .ident("missing")
        .rows::<Vec<Count>>()
        .execute(&exec)
        .expect_err("no such table");

    assert_eq!(open_statements(&mut exec), before);
}

#[test]
fn a_streamed_run_time_statement_is_not_kept() {
    let mut exec = executor();
    let before = open_statements(&mut exec);

    let all = raw()
        .sql("SELECT id FROM ")
        .ident("notes")
        .rows::<Vec<Count>>()
        .streamed()
        .execute(&exec)
        .count();
    let mut early = raw()
        .sql("SELECT id FROM ")
        .ident("notes")
        .rows::<Vec<Count>>()
        .streamed()
        .execute(&exec);

    early.next().expect("a first row").expect("it reads");
    drop(early);

    assert_eq!(all, 3);
    assert_eq!(open_statements(&mut exec), before);
}
