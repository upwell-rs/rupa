//! What building a schema refuses, and where it says the statement is.

use std::error::Error as StdError;

use sqlparser::tokenizer::TokenizerError;

use super::{fold, refusal};
use crate::fold::tests::OPAQUE;
use crate::{Engine, FoldErrorKind, Folder, Plan, ScriptError, SyntaxError};

#[test]
fn a_refused_statement_is_told_by_file_line_and_text() {
    let script = "-- Notes\n-- 2026-12-21\n\nCREATE TABLE notes (id int);\n\n\
                  -- fills them\nCREATE TABLE copy\n    AS SELECT * FROM notes;\n";
    let refused = refusal(&[script]);
    let statement = refused.statement.as_ref().expect("a statement");
    let mut folder = Folder::new(Engine::Postgres);
    let below = folder
        .script("2_copy.sql", 10, script)
        .expect_err("the copy can't be read");

    assert_eq!(statement.line, 7);
    assert_eq!(
        statement.text,
        "CREATE TABLE copy\n    AS SELECT * FROM notes"
    );
    assert_eq!(
        refused.to_string(),
        "1, line 7 (`CREATE TABLE copy` ...): rupa can't read what the step changes"
    );
    assert_eq!(
        below.to_string(),
        "2_copy.sql, line 16 (`CREATE TABLE copy` ...): rupa can't read what the step changes"
    );
}

#[test]
fn a_sql_step_is_told_by_its_step_too() {
    let mut folder = Folder::new(Engine::Postgres);
    let refused = folder
        .plan(
            "3",
            &Plan::new()
                .sql("CREATE TABLE notes (id int)")
                .sql("DROP TABLE notes;\nDROP TABLE notes"),
        )
        .expect_err("the table is gone");

    assert_eq!(
        refused.to_string(),
        "3, step 2, line 2 (`DROP TABLE notes`): table `notes` was dropped by 3"
    );
}

#[test]
fn a_native_step_of_another_engine_cant_be_read() {
    let mut folder = Folder::new(Engine::Postgres);
    let refused = folder
        .plan("1", &Plan::new().native(Engine::MySql, "DROP TABLE a"))
        .expect_err("the step isn't for PostgreSQL");

    assert!(matches!(*refused.kind, FoldErrorKind::Unreadable));
    assert_eq!(refused.statement, None);
}

#[test]
fn a_script_no_migration_may_run_keeps_its_error() {
    let refused = refusal(&["CREATE TABLE a (id int);\nCOMMIT;"]);
    let source = refused.source().expect("a source");

    assert!(
        matches!(
            *refused.kind,
            FoldErrorKind::Script(ScriptError::Forbidden { .. })
        ),
        "{refused:?}"
    );
    assert!(source.is::<ScriptError>());
    assert_eq!(refused.statement.expect("a line").line, 2);
}

#[test]
fn sql_that_doesnt_split_into_words_keeps_the_tokenizers_error() {
    let refused = refusal(&["CREATE TABLE a (id int);\nCOMMENT ON TABLE a IS U&'\\zz';"]);
    let syntax = refused.source().expect("a source");

    assert!(
        matches!(*refused.kind, FoldErrorKind::Syntax(_)),
        "{refused:?}"
    );
    assert!(syntax.is::<SyntaxError>());
    assert!(
        syntax
            .source()
            .is_some_and(|error| error.is::<TokenizerError>())
    );
    assert_eq!(refused.statement.expect("a line").line, 2);
}

#[test]
fn what_scripts_dropped_renamed_or_never_made_is_refused() {
    let notes = "CREATE TABLE notes (id int PRIMARY KEY, title text)";

    for (scripts, expected) in [
        (
            [notes, "ALTER TABLE notes DROP title, DROP title", ""],
            "2, line 1 (`ALTER TABLE notes DROP title, DROP title`): \
             column `title` of table `notes` was dropped by 2",
        ),
        (
            [
                notes,
                "ALTER TABLE notes RENAME title TO t",
                "CREATE INDEX i ON notes (title)",
            ],
            "3, line 1 (`CREATE INDEX i ON notes (title)`): \
             column `title` of table `notes` was renamed to `t` by 2",
        ),
        (
            [notes, notes, ""],
            "2, line 1 (`CREATE TABLE notes (id int PRIMARY KEY, title text)`): \
             table `notes` exists already, created by 1",
        ),
        (
            [notes, "ALTER TABLE users ADD x int", ""],
            "2, line 1 (`ALTER TABLE users ADD x int`): \
             no earlier migration creates table `users`",
        ),
        (
            [
                "CREATE TYPE mood AS ENUM ()",
                "CREATE TABLE t (m mood)",
                "DROP TYPE mood",
            ],
            "3, line 1 (`DROP TYPE mood`): \
             type `mood` is still used by column `m` of table `t`",
        ),
    ] {
        assert_eq!(refusal(&scripts).to_string(), expected);
    }
}

#[test]
fn a_drop_that_cascades_to_what_is_known_cant_be_read() {
    let table = "CREATE FUNCTION f() RETURNS int LANGUAGE sql AS 'SELECT 1';
                 CREATE TABLE app.t (a int DEFAULT f())";

    for drop in ["DROP FUNCTION f() CASCADE", "DROP SCHEMA app CASCADE"] {
        assert!(
            matches!(*refusal(&[table, drop]).kind, FoldErrorKind::Unreadable),
            "{drop}"
        );
    }

    for drop in ["DROP FUNCTION g() CASCADE", "DROP SCHEMA other CASCADE"] {
        assert!(fold(&[table, drop]).is_ok(), "{drop}");
    }
}

#[test]
fn an_opaque_body_cant_be_read() {
    assert!(matches!(
        *refusal(&[OPAQUE]).kind,
        FoldErrorKind::Unreadable
    ));
}
