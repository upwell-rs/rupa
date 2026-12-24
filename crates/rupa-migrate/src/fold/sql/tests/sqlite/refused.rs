//! What can't be read, or contradicts what came before.

use super::*;

#[test]
fn what_may_change_more_than_it_says_cant_be_read() {
    assert_unreadable(
        "CREATE TABLE t (a INT)",
        &[
            "CREATE TABLE u AS SELECT * FROM t",
            "CREATE VIRTUAL TABLE u USING fts5(body)",
            "PRAGMA writable_schema = ON",
            "PRAGMA main.legacy_alter_table(1)",
            "UPDATE sqlite_schema SET sql = 'x'",
            "DELETE FROM main.\"sqlite_master\"",
            "WITH x AS (SELECT 1) UPDATE sqlite_master SET sql = 'x'",
            "ATTACH 'other.db' AS other",
            "CREATE TABLE other.u (a INT)",
            "DROP TABLE other.t",
            "BEGIN",
            "COMMIT",
            "SAVEPOINT x",
        ],
    );
}

#[test]
fn what_sqlite_doesnt_take_isnt_read_as_something_else() {
    assert_unreadable(
        "CREATE TABLE t (a INT)",
        &[
            "ALTER TABLE t ADD CONSTRAINT c CHECK (a > 0)",
            "ALTER TABLE t ADD CHECK (a > 0)",
            "ALTER TABLE t ADD COLUMN b INT UNIQUE",
            "ALTER TABLE t ADD COLUMN b INTEGER PRIMARY KEY",
            "ALTER TABLE t ADD b INT, ADD c INT",
            "ALTER TABLE t DROP COLUMN IF EXISTS a",
            "ALTER TABLE t DROP CONSTRAINT c",
            "ALTER TABLE t ALTER COLUMN a TYPE TEXT",
            "ALTER TABLE t RENAME TO main.u",
            "DROP TABLE t, u",
            "DROP TABLE t CASCADE",
            "CREATE TABLE u (a INT, PRIMARY KEY (b))",
            "CREATE TABLE u (a INT PRIMARY KEY, b INT PRIMARY KEY)",
            "CREATE TABLE u (a INT, UNIQUE (a, A))",
            "CREATE TABLE u (a INT, UNIQUE (a + 1))",
            "CREATE TABLE u (a INT, CHECK (a > 0), b INT)",
            "CREATE TABLE u (a INT) WITHOUT ROWID",
            "CREATE TABLE u (a INT) ENGINE = InnoDB",
            "CREATE INDEX i ON main.t (a)",
            "CREATE INDEX i ON t USING btree (a)",
            "TRUNCATE t",
        ],
    );
}

#[test]
fn what_is_missing_or_there_is_refused_by_name() {
    let known = "CREATE TABLE t (a INT); CREATE INDEX i ON t (a);";

    for (sql, message) in [
        ("CREATE TABLE T (b INT)", "table `T` exists already"),
        ("CREATE INDEX I ON t (a)", "exists already"),
        ("DROP TABLE u", "no earlier migration creates table `u`"),
        ("ALTER TABLE t DROP b", "no earlier migration creates"),
        ("DROP TABLE t; DROP INDEX i", "was dropped"),
        ("DROP TABLE t; ALTER TABLE t ADD b INT", "was dropped"),
    ] {
        let refused = refusal(&format!("{known}{sql}"));

        assert!(refused.to_string().contains(message), "{sql}: {refused}");
    }
}

#[test]
fn a_refusal_names_the_line_of_the_statement() {
    let refused = refusal(
        "CREATE TABLE t (a INT);\nCREATE TRIGGER x INSERT ON t BEGIN\n  SELECT 1;\nEND;\n\nBEGIN",
    );
    let statement = refused.statement.expect("a statement");

    assert_eq!((statement.line, statement.text.as_str()), (6, "BEGIN"));
}

#[test]
fn a_trigger_without_an_end_is_refused() {
    let refused = refusal("CREATE TRIGGER x INSERT ON t BEGIN SELECT 1;");

    assert!(
        matches!(*refused.kind, FoldErrorKind::Script(_)),
        "{refused:?}"
    );
}
