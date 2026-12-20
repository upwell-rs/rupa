//! Names chosen at run time (`raw().ident(..)`) are only ever names to
//! SQLite. It reads a double-quoted name that matches nothing as a string, so
//! a misspelled column would turn a condition into a comparison of constants.

mod common;

use common::Count;
use rupa::{Execute as _, raw};
use rupa_driver_rusqlite::{SqliteError, SqliteExecutor};

/// A `notes` table of three rows, its second column named `age`, a name
/// holding a backtick and one holding a double quote.
fn executor() -> SqliteExecutor {
    let mut exec = SqliteExecutor::open_in_memory().expect("open");

    exec.connection()
        .execute_batch(
            r#"CREATE TABLE notes (id INTEGER PRIMARY KEY, age INTEGER, "a`b" INTEGER, "a""b" INTEGER);
               INSERT INTO notes VALUES (1, 10, 10, 10), (2, 20, 20, 20), (3, 40, 40, 40);"#,
        )
        .expect("schema");

    exec
}

/// Deletes the notes whose `column` is above 30.
fn delete_above_30(exec: &SqliteExecutor, column: &'static str) -> Result<u64, SqliteError> {
    raw()
        .sql("DELETE FROM notes WHERE ")
        .ident(column)
        .sql(" > ")
        .bind(30i64)
        .affected()
        .execute(exec)
}

fn remaining(exec: &SqliteExecutor) -> usize {
    raw()
        .sql("SELECT id FROM notes")
        .rows::<Vec<Count>>()
        .execute(exec)
        .expect("reads")
        .len()
}

#[test]
fn a_name_that_matches_no_column_fails() {
    for missing in ["agee", "ag`e", r#"ag"e"#] {
        let exec = executor();

        let result = delete_above_30(&exec, missing);

        assert_eq!(remaining(&exec), 3, "{missing}");

        let error = result.expect_err("no such column");

        assert!(
            format!("{error:?}").contains("no such column"),
            "{missing}: {error:?}"
        );
    }
}

#[test]
fn a_name_holding_a_quote_names_its_column() {
    for column in ["age", "a`b", r#"a"b"#] {
        let exec = executor();

        let deleted = delete_above_30(&exec, column).expect("deletes");

        assert_eq!(deleted, 1, "{column}");
        assert_eq!(remaining(&exec), 2, "{column}");
    }
}
