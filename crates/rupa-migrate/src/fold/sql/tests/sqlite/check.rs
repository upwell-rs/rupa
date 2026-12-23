//! What a check of a catalog makes of SQLite's SQL: it follows what it can
//! read, and refuses nothing the database may run.

use super::super::check::{assert_never_refused, check_on, scripts};
use super::*;

/// SQL a target may run however it came to its schema.
const SCRIPT: &str = include_str!("check.sql");

#[test]
fn no_run_the_database_takes_is_refused_from_any_statement_on() {
    for unreadable in [
        "CREATE VIRTUAL TABLE unread USING fts5(body)",
        "PRAGMA writable_schema = ON; UPDATE sqlite_schema SET sql = 'x'",
    ] {
        assert_never_refused(Engine::Sqlite, SCRIPT, unreadable);
    }
}

#[test]
fn the_script_of_the_check_folds() {
    let schema = folded(SCRIPT);

    assert_eq!(columns(&schema, "users"), ["id"]);
}

#[test]
fn what_sql_dropped_or_made_is_followed() {
    let refused = |sql: &[&'static str]| check_on(Engine::Sqlite, &scripts(sql)).err();
    let create = "CREATE TABLE t (a INT, b INT)";

    assert!(matches!(
        refused(&[create, "CREATE TABLE T (a INT)"]),
        Some(FoldErrorKind::Exists { by: 1, .. })
    ));
    assert!(matches!(
        refused(&[
            create,
            "ALTER TABLE t DROP b",
            "ALTER TABLE t DROP COLUMN b"
        ]),
        Some(FoldErrorKind::Dropped { by: 2, .. })
    ));
    assert!(matches!(
        refused(&[create, "ALTER TABLE t RENAME TO u", "DROP TABLE t"]),
        Some(FoldErrorKind::Renamed { by: 2, .. })
    ));
}

#[test]
fn what_may_be_a_string_or_another_table_isnt_refused() {
    let taken = |sql: &[&'static str]| check_on(Engine::Sqlite, &scripts(sql));
    let create = "CREATE TABLE t (a INT, b INT)";

    for sql in [
        &[
            create,
            "ALTER TABLE t DROP b",
            "CREATE INDEX i ON t (\"b\")",
        ][..],
        &[
            create,
            "ALTER TABLE t ADD untyped",
            "ALTER TABLE t ADD untyped INT",
        ],
        &[
            create,
            "CREATE TEMP TABLE t (c INT)",
            "DROP TABLE t",
            "ALTER TABLE t DROP b",
        ],
        &[create, "DROP TABLE t", "ATTACH 'x' AS y", "DROP TABLE t"],
    ] {
        let context = taken(sql);

        assert!(context.is_ok(), "{sql:?}: {context:?}");
    }
}
