//! Tests of reading MySQL's SQL. What a server makes of it was looked up on
//! 8.0 and 8.4, and the conformance corpus compares the same with one.

mod alter;
mod attributes;
mod check;
mod indexes;
mod keys;
mod refused;
mod shown;
mod types;

use super::{assert_hides, assert_unreadable_on, columns, folded_on, refusal_on, table};
use crate::{DatabaseIndexPart, DatabaseSchema, Engine, FoldError, FoldErrorKind};

/// The schema `script` leaves behind.
fn folded(script: &str) -> DatabaseSchema {
    folded_on(Engine::MySql, script)
}

/// Why `script` doesn't fold.
fn refusal(script: &str) -> FoldError {
    refusal_on(Engine::MySql, script)
}

/// Checks that each of `statements` can't be read, after `before`.
fn assert_unreadable(before: &str, statements: &[&str]) {
    assert_unreadable_on(Engine::MySql, before, statements);
}

/// The index `table` has: `name (part, part)`, in order of name, with `!`
/// after the name of a unique one.
fn indexes(schema: &DatabaseSchema, name: &str) -> Vec<String> {
    let table = table(schema, name);
    let uniques = table.uniques.iter().map(|own| {
        format!(
            "{}! ({})",
            own.name.as_deref().unwrap_or("?"),
            own.columns.join(", ")
        )
    });
    let mut all: Vec<_> = table
        .indexes
        .iter()
        .map(|own| {
            let parts: Vec<_> = own
                .parts
                .iter()
                .map(|part| match part {
                    DatabaseIndexPart::Column(column) => column.clone(),
                    DatabaseIndexPart::Prefix { column, length } => format!("{column}({length})"),
                    DatabaseIndexPart::Expression(text) => format!("({text})"),
                })
                .collect();
            let unique = if own.unique { "!" } else { "" };

            format!("{}{unique} ({})", own.name, parts.join(", "))
        })
        .chain(uniques)
        .collect();

    all.sort();

    all
}

/// The names of the foreign keys of table `name`, in order.
fn foreign_keys(schema: &DatabaseSchema, name: &str) -> Vec<String> {
    let mut names: Vec<_> = table(schema, name)
        .foreign_keys
        .iter()
        .map(|own| own.name.clone().expect("MySQL names every foreign key"))
        .collect();

    names.sort();

    names
}
