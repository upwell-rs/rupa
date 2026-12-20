//! Statements whose text is made at run time (`raw().ident(..)`,
//! `raw().sql_unchecked(..)`) on a real MySQL 8 (Docker): the connection is
//! left with no open prepared statement of theirs, whether they succeed, fail
//! or are streamed and dropped early. Static statements stay in the
//! statement cache.

mod common;

use common::{Count, Server};
use mysql::prelude::Queryable;
use rupa::{Execute as _, Query, raw};
use rupa_driver_mysql::MySqlExecutor;

const OPEN_STATEMENTS: &str = "SELECT COUNT(*) FROM performance_schema.prepared_statements_instances \
     WHERE OWNER_THREAD_ID = (SELECT THREAD_ID FROM performance_schema.threads \
     WHERE PROCESSLIST_ID = CONNECTION_ID())";

/// The prepared statements the server holds open for the executor's
/// connection.
fn open_statements(exec: &mut MySqlExecutor) -> u64 {
    exec.connection()
        .query_first(OPEN_STATEMENTS)
        .expect("count")
        .expect("a row")
}

fn notes() -> Query<Vec<Count>> {
    raw()
        .sql("SELECT id FROM ")
        .ident("notes")
        .sql_unchecked(" ORDER BY id")
        .rows::<Vec<Count>>()
}

fn streamed_notes() -> Query<impl Iterator<Item = Count>> {
    notes().streamed()
}

/// A static statement is kept by the statement cache, which is what the
/// counts for run-time statements are measured against.
fn a_static_statement_is_kept(exec: &mut MySqlExecutor) {
    let before = open_statements(exec);

    raw()
        .sql("SELECT id FROM notes")
        .rows::<Vec<Count>>()
        .execute(&*exec)
        .expect("reads");

    assert_eq!(open_statements(exec), before + 1);
}

fn a_run_time_statement_that_succeeds_is_closed(exec: &mut MySqlExecutor) {
    let before = open_statements(exec);

    for _ in 0..3 {
        assert_eq!(notes().execute(&*exec).expect("reads").len(), 3);
    }

    let affected = raw()
        .sql("UPDATE ")
        .ident("notes")
        .sql_unchecked(" SET id = id WHERE id = 1")
        .affected()
        .execute(&*exec)
        .expect("updates");

    assert_eq!(affected, 1);
    assert_eq!(open_statements(exec), before);
}

fn a_run_time_statement_that_fails_is_closed(exec: &mut MySqlExecutor) {
    let before = open_statements(exec);

    let failed = raw()
        .sql("INSERT INTO ")
        .ident("notes")
        .sql_unchecked(" VALUES (1)")
        .affected()
        .execute(&*exec);

    failed.expect_err("the key exists");
    raw()
        .sql("SELECT id FROM ")
        .ident("missing")
        .rows::<Vec<Count>>()
        .execute(&*exec)
        .expect_err("no such table");

    assert_eq!(open_statements(exec), before);
}

fn a_streamed_run_time_statement_is_closed(exec: &mut MySqlExecutor) {
    let before = open_statements(exec);

    assert_eq!(streamed_notes().execute(&*exec).count(), 3);

    let mut early = streamed_notes().execute(&*exec);

    early.next().expect("a first row").expect("it reads");
    drop(early);

    let never_read = streamed_notes().execute(&*exec);

    drop(never_read);

    assert_eq!(open_statements(exec), before);
}

#[test]
fn run_time_statements() {
    let server = Server::start();
    let mut exec = server.connect();

    exec.script("CREATE TABLE notes (id INT PRIMARY KEY); INSERT INTO notes VALUES (1), (2), (3)")
        .expect("schema");

    a_run_time_statement_that_succeeds_is_closed(&mut exec);
    a_run_time_statement_that_fails_is_closed(&mut exec);
    a_streamed_run_time_statement_is_closed(&mut exec);
    a_static_statement_is_kept(&mut exec);
}
