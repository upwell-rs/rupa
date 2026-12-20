//! Statements whose text is made at run time (`raw().ident(..)`,
//! `raw().sql_unchecked(..)`) are prepared for one call: SQLite is left with
//! no prepared statement of theirs, buffered, streamed, dropped early or
//! failed. Static statements stay in the statement cache.

mod common;

use common::Count;
use rupa::core::prepared::StaticQuery;
use rupa::sync::Executor as _;
use rupa::{Execute as _, Query, raw};
use rupa_driver_rusqlite::SqliteExecutor;

/// The prepared statements the connection has not finalized: the ones its
/// statement cache keeps, and any a running statement holds. rusqlite has
/// no safe way to count them (its own walk over them is private), so this
/// walks SQLite's list of them.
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

fn ids_of(table: &'static str) -> Query<Vec<Count>> {
    raw()
        .sql("SELECT id FROM ")
        .ident(table)
        .rows::<Vec<Count>>()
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
        let rows = ids_of(table).execute(&exec).expect("reads");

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

    ids_of("missing").execute(&exec).expect_err("no such table");

    assert_eq!(open_statements(&mut exec), before);
}

#[test]
fn a_streamed_run_time_statement_is_not_kept() {
    let mut exec = executor();
    let before = open_statements(&mut exec);

    let all = ids_of("notes").streamed().execute(&exec).count();
    let mut early = ids_of("notes").streamed().execute(&exec);

    early.next().expect("a first row").expect("it reads");
    drop(early);

    assert_eq!(all, 3);
    assert_eq!(open_statements(&mut exec), before);
}

fn notes_ids() -> Query<Vec<Count>> {
    ids_of("notes")
}

static NOTES: StaticQuery<Vec<Count>> = StaticQuery::new(notes_ids);

fn run_built_once(exec: &SqliteExecutor) -> Vec<Count> {
    let query = NOTES.query();

    exec.execute_bound(NOTES.bind(&[]), query.expect())
        .expect("runs")
        .decode_for(query)
        .expect("decodes")
}

/// A statement built once keeps its prepared statement whatever its text was
/// made from: the second call reuses the first's, and both read every row.
#[test]
fn a_statement_built_once_from_run_time_text_is_kept() {
    let mut exec = executor();
    let before = open_statements(&mut exec);
    let ids = [Count(1), Count(2), Count(3)];

    assert_eq!(run_built_once(&exec), ids);
    assert_eq!(open_statements(&mut exec), before + 1);
    assert_eq!(run_built_once(&exec), ids);
    assert_eq!(open_statements(&mut exec), before + 1);
}
