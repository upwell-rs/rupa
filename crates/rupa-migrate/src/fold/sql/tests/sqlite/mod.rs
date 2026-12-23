//! Tests of reading SQLite's SQL. What it makes of it was looked up on 3.51,
//! and the conformance corpus compares the same with a database.

mod alter;
mod check;
mod keys;
mod rebuild;
mod refused;
mod shown;
mod tables;

use super::{assert_hides, columns, fold_on, table};
use crate::{DatabaseSchema, Engine, FoldError, FoldErrorKind, Supplied};

/// The schema `script` leaves behind.
fn folded(script: &str) -> DatabaseSchema {
    fold_on(Engine::Sqlite, &[script]).unwrap_or_else(|error| panic!("{script}: {error}"))
}

/// Why `script` doesn't fold.
fn refusal(script: &str) -> FoldError {
    match fold_on(Engine::Sqlite, &[script]) {
        Ok(schema) => panic!("{script} folds: {schema:?}"),
        Err(error) => error,
    }
}

/// Checks that each of `statements` can't be read, after `before`.
fn assert_unreadable(before: &str, statements: &[&str]) {
    for sql in statements {
        let refused = refusal(&format!("{before};\n{sql}"));

        assert!(
            matches!(*refused.kind, FoldErrorKind::Unreadable),
            "{sql}: {refused:?}"
        );
    }
}

/// How the columns of table `name` are supplied.
fn supplied(schema: &DatabaseSchema, name: &str) -> Vec<Option<Supplied>> {
    table(schema, name)
        .columns
        .iter()
        .map(|column| column.supplied)
        .collect()
}

/// The foreign keys of table `name`: `columns -> table (columns)`.
fn foreign_keys(schema: &DatabaseSchema, name: &str) -> Vec<String> {
    table(schema, name)
        .foreign_keys
        .iter()
        .map(|own| {
            format!(
                "{} -> {} ({})",
                own.columns.join(", "),
                own.table,
                own.references.join(", ")
            )
        })
        .collect()
}
