//! The statements that change an enum's columns, and the queries before them.

use rupa_core::Value;

use super::definition::{Reported, definition, literal, renamed_default};
use crate::enums::quote;
use crate::{EnumChange, EnumColumn, EnumColumnError};

/// The most labels a `SET` holds.
const SET_LABELS: usize = 64;

/// The columns of table `?` in schema `?` (`NULL`: the selected database):
/// name, type, and what else the server does with it.
pub const COLUMNS: &str = "
    SELECT COLUMN_NAME, COLUMN_TYPE, EXTRA
    FROM information_schema.COLUMNS
    WHERE TABLE_SCHEMA = COALESCE(?, DATABASE()) AND TABLE_NAME = ?
    ORDER BY ORDINAL_POSITION";

/// The foreign keys on a column of a table in a schema (`NULL`: the selected
/// database), given twice: each names the column, then the one it is keyed
/// with.
pub const KEYS: &str = "
    SELECT TABLE_SCHEMA, TABLE_NAME, COLUMN_NAME,
        REFERENCED_TABLE_SCHEMA, REFERENCED_TABLE_NAME, REFERENCED_COLUMN_NAME
    FROM information_schema.KEY_COLUMN_USAGE
    WHERE TABLE_SCHEMA = COALESCE(?, DATABASE()) AND TABLE_NAME = ? AND COLUMN_NAME = ?
        AND REFERENCED_COLUMN_NAME IS NOT NULL
    UNION ALL
    SELECT REFERENCED_TABLE_SCHEMA, REFERENCED_TABLE_NAME, REFERENCED_COLUMN_NAME,
        TABLE_SCHEMA, TABLE_NAME, COLUMN_NAME
    FROM information_schema.KEY_COLUMN_USAGE
    WHERE REFERENCED_TABLE_SCHEMA = COALESCE(?, DATABASE())
        AND REFERENCED_TABLE_NAME = ? AND REFERENCED_COLUMN_NAME = ?";

/// The session settings that a change replaces.
pub const SETTINGS: &str = "SELECT @@SESSION.sql_mode, @@SESSION.foreign_key_checks";

/// The settings under which a column is restated. `SHOW CREATE TABLE` escapes
/// backslashes, so its text is only read back without
/// `NO_BACKSLASH_ESCAPES`; and strict mode refuses to drop a label a row
/// still has.
pub const RESTATING: &str = "SET SESSION sql_mode = 'STRICT_ALL_TABLES'";

/// Stops checking foreign keys: MySQL refuses to move the labels of a column
/// of one while it does.
pub const UNCHECKED: &str = "SET SESSION foreign_key_checks = 0";

/// Puts back what [`SETTINGS`] read.
pub const RESTORE: &str = "SET SESSION sql_mode = ?, SESSION foreign_key_checks = ?";

/// The parameters of [`COLUMNS`] for the table of `column`.
pub fn columns_params(column: &EnumColumn) -> [Value; 2] {
    let schema = column
        .schema
        .clone()
        .map_or(Value::Null(rupa_core::SqlType::Text), Value::Text);

    [schema, Value::Text(column.table.clone())]
}

/// The parameters of [`KEYS`] for `column`.
pub fn keys_params(column: &EnumColumn) -> Vec<Value> {
    let own = columns_params(column)
        .into_iter()
        .chain([Value::Text(column.column.clone())]);

    own.clone().chain(own).collect()
}

/// Whether the rows of [`KEYS`] for every column that changes name no other
/// column, so that the keys hold again once all of them changed. Otherwise
/// MySQL has to check them, and refuses what would break one.
pub fn are_closed(keys: &[Vec<Value>]) -> bool {
    let same = |a: &[Value], b: &[Value]| {
        a.iter().zip(b).all(|names| match names {
            (Value::Text(a), Value::Text(b)) => a.eq_ignore_ascii_case(b),
            _ => false,
        })
    };

    keys.iter()
        .filter_map(|key| key.split_at_checked(3))
        .all(|(_, other)| keys.iter().any(|key| same(&key[..3], other)))
}

/// The query of the definition of the table of `column`.
pub fn show_create(column: &EnumColumn) -> String {
    format!("SHOW CREATE TABLE {}", column.table_name('`'))
}

/// The statements that make `change` to `column`, given the rows of
/// [`COLUMNS`] and the text `SHOW CREATE TABLE` returns; none if it is made
/// already. A column that an interrupted run left with both the old and the
/// new label goes on from there.
pub fn statements(
    change: &EnumChange,
    column: &EnumColumn,
    rows: Vec<Vec<Value>>,
    create: &str,
) -> Result<Vec<String>, EnumColumnError> {
    let reported: Vec<_> = rows.into_iter().filter_map(Reported::read).collect();
    let own = reported
        .iter()
        .find(|own| own.name.eq_ignore_ascii_case(&column.column))
        .ok_or_else(|| missing(column))?;
    let (name, found) = definition(create, &own.name)
        .filter(|(_, found)| found.set == column.set)
        .ok_or_else(|| EnumColumnError::Type {
            table: column.table.clone(),
            column: column.column.clone(),
            found: own.ty.clone(),
        })?;
    let between = change.rename.map(|(from, to)| column.between(from, to));

    if found.labels == column.after {
        return Ok(Vec::new());
    }

    let half = between.as_ref().is_some_and(|b| found.labels == *b);

    if !half && found.labels != column.before {
        return Err(EnumColumnError::Labels {
            table: column.table.clone(),
            column: column.column.clone(),
            expected: column
                .before
                .iter()
                .map(|label| (*label).to_owned())
                .collect(),
            found: found.labels,
        });
    }

    let widest = between.as_deref().unwrap_or(&column.after);

    if column.set && widest.len() > SET_LABELS {
        let added = widest.iter().find(|label| !column.before.contains(label));

        return Err(EnumColumnError::Full {
            table: column.table.clone(),
            column: column.column.clone(),
            label: added.copied().unwrap_or_default().to_owned(),
        });
    }

    let rest = change.rename.map_or_else(
        || found.rest.to_owned(),
        |(from, to)| renamed_default(found.rest, from, to, column.set),
    );
    let modify = |labels: &[&str]| {
        let labels: Vec<_> = labels.iter().map(|label| literal(label)).collect();

        format!(
            "ALTER TABLE {} MODIFY COLUMN {name} {}({}){rest}",
            column.table_name('`'),
            if column.set { "set" } else { "enum" },
            labels.join(",")
        )
    };
    let mut statements = Vec::with_capacity(3);

    if let (Some((from, to)), Some(between)) = (change.rename, &between) {
        if !half {
            statements.push(modify(between));
        }

        if !own.is_generated() {
            statements.push(update(column, (from, to), between, &reported));
        }
    }

    statements.push(modify(&column.after));

    Ok(statements)
}

/// The refusal of a column that isn't there.
pub fn missing(column: &EnumColumn) -> EnumColumnError {
    EnumColumnError::Missing {
        table: column.table.clone(),
        column: column.column.clone(),
    }
}

/// The `UPDATE` that renames a label in the rows, once `column` has the
/// `labels` with both. It keeps the timestamps the server would set.
fn update(
    column: &EnumColumn,
    (from, to): (&str, &str),
    labels: &[&str],
    reported: &[Reported],
) -> String {
    let own = quote(&column.column, '`');
    let (mut assignments, rows) = column.set_bits(from, to, labels).unwrap_or_else(|| {
        (
            format!("{own} = {}", literal(to)),
            format!("{own} = {}", literal(from)),
        )
    });

    for other in reported.iter().filter(|other| other.follows_updates()) {
        let name = quote(&other.name, '`');

        assignments.push_str(&format!(", {name} = {name}"));
    }

    format!(
        "UPDATE {} SET {assignments} WHERE {rows}",
        column.table_name('`')
    )
}
