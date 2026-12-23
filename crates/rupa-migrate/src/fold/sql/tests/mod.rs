//! Tests of reading SQL, PostgreSQL's here and that of MySQL and SQLite in
//! modules of their own: what each statement does to the schema, what is
//! refused where, and what a check of a catalog makes of it. The conformance
//! corpus compares the same with a database.

mod asides;
mod cascades;
mod check;
mod columns;
mod docs;
mod doubts;
mod expressions;
mod keys;
mod labels;
mod mysql;
mod names;
mod objects;
mod redacted;
mod refused;
mod sqlite;
mod statements;

use crate::{DatabaseSchema, DatabaseTable, Engine, FoldError, FoldErrorKind, Folder};

/// Folds `scripts`, each named by its position.
fn fold(scripts: &[&str]) -> Result<DatabaseSchema, FoldError> {
    fold_on(Engine::Postgres, scripts)
}

/// Folds `scripts` of `engine`, each named by its position.
fn fold_on(engine: Engine, scripts: &[&str]) -> Result<DatabaseSchema, FoldError> {
    let mut folder = Folder::new(engine);

    for (index, script) in scripts.iter().enumerate() {
        folder.script(&(index + 1).to_string(), 1, script)?;
    }

    Ok(folder.finish())
}

/// The schema `script` leaves behind.
fn folded(script: &str) -> DatabaseSchema {
    folded_on(Engine::Postgres, script)
}

/// The schema `script` of `engine` leaves behind.
fn folded_on(engine: Engine, script: &str) -> DatabaseSchema {
    fold_on(engine, &[script]).unwrap_or_else(|error| panic!("{script}: {error}"))
}

/// Why `script` of `engine` doesn't fold.
fn refusal_on(engine: Engine, script: &str) -> FoldError {
    match fold_on(engine, &[script]) {
        Ok(schema) => panic!("{script} folds: {schema:?}"),
        Err(error) => error,
    }
}

/// Checks that each of `statements` of `engine` can't be read, after `before`.
fn assert_unreadable_on(engine: Engine, before: &str, statements: &[&str]) {
    for sql in statements {
        let refused = refusal_on(engine, &format!("{before};\n{sql}"));

        assert!(
            matches!(*refused.kind, FoldErrorKind::Unreadable),
            "{sql}: {refused:?}"
        );
    }
}

/// Why `scripts` don't fold.
fn refusal(scripts: &[&str]) -> FoldError {
    fold(scripts).expect_err("the scripts don't fold")
}

/// Checks that `scripts` don't fold since rupa can't read what they change.
fn assert_unreadable(scripts: &[&str]) {
    let refused = refusal(scripts);

    assert!(
        matches!(*refused.kind, FoldErrorKind::Unreadable),
        "{scripts:?}: {refused:?}"
    );
}

/// Checks that neither form of `refused`, the error for `sql`, shows the
/// `secret` in it, and that `Display` shows the statement as `expected`.
fn assert_hides(refused: &FoldError, sql: &str, secret: &str, expected: &str) {
    let displayed = refused.to_string();
    let debugged = format!("{refused:?}");

    assert!(
        displayed.contains(&format!("(`{expected}`)")),
        "{sql}: {displayed}"
    );
    assert!(!displayed.contains(secret), "{sql}: {displayed}");
    assert!(!debugged.contains(secret), "{sql}: {debugged}");
}

/// Table `name` of `schema`.
fn table<'s>(schema: &'s DatabaseSchema, name: &str) -> &'s DatabaseTable {
    schema
        .tables
        .iter()
        .find(|table| table.name == name)
        .unwrap_or_else(|| panic!("table {name} in {schema:?}"))
}

/// The names of the columns of table `name`.
fn columns<'s>(schema: &'s DatabaseSchema, name: &str) -> Vec<&'s str> {
    table(schema, name)
        .columns
        .iter()
        .map(|column| column.name.as_str())
        .collect()
}
