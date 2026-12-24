//! Tests of reading SQLite's SQL. What it makes of it was looked up on 3.51,
//! and the conformance corpus compares the same with a database.

mod alter;
mod check;
mod keys;
mod rebuild;
mod refused;
mod shown;
mod tables;

use super::{assert_hides, assert_unreadable_on, columns, folded_on, refusal_on, table};
use crate::{DatabaseSchema, Engine, FoldError, FoldErrorKind, Supplied};

/// The schema `script` leaves behind.
fn folded(script: &str) -> DatabaseSchema {
    folded_on(Engine::Sqlite, script)
}

/// Why `script` doesn't fold.
fn refusal(script: &str) -> FoldError {
    refusal_on(Engine::Sqlite, script)
}

/// Checks that each of `statements` can't be read, after `before`.
fn assert_unreadable(before: &str, statements: &[&str]) {
    assert_unreadable_on(Engine::Sqlite, before, statements);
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
