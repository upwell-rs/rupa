//! `ALTER TABLE`, and the statements on an index, which are short for one.

use sqlparser::tokenizer::Token;

use super::columns::{column, default_value};
use super::keys::{index_head, index_key, is_table_key, table_key};
use super::options::{partitioning, table_option};
use super::tokens::{ident, is, name, value};
use crate::Supplied;
use crate::fold::sql::change::{Change, ColumnEdit};
use crate::fold::sql::cursor::{Cursor, Read, Unread};
use crate::fold::sql::whole::{ColumnChange, DroppedKey, TableChange};

/// How the clauses start that change nothing a schema holds.
const SKIPPED: [&[&str]; 25] = [
    &["ALTER", "INDEX"],
    &["ALTER", "CHECK"],
    &["ALTER", "CONSTRAINT"],
    &["DISABLE", "KEYS"],
    &["ENABLE", "KEYS"],
    &["FORCE"],
    &["ORDER", "BY"],
    &["WITH", "VALIDATION"],
    &["WITHOUT", "VALIDATION"],
    &["ADD", "PARTITION"],
    &["ANALYZE", "PARTITION"],
    &["CHECK", "PARTITION"],
    &["COALESCE", "PARTITION"],
    &["DISCARD"],
    &["DROP", "PARTITION"],
    &["EXCHANGE", "PARTITION"],
    &["IMPORT"],
    &["OPTIMIZE", "PARTITION"],
    &["REBUILD", "PARTITION"],
    &["REMOVE", "PARTITIONING"],
    &["REORGANIZE", "PARTITION"],
    &["REPAIR", "PARTITION"],
    &["TRUNCATE", "PARTITION"],
    &["SECONDARY_LOAD"],
    &["SECONDARY_UNLOAD"],
];

/// What starts a clause with the names of partitions, which commas separate as
/// they do clauses, so that it is the last one.
const ON_PARTITIONS: [&[&str]; 10] = [
    &["ANALYZE", "PARTITION"],
    &["CHECK", "PARTITION"],
    &["DISCARD", "PARTITION"],
    &["DROP", "PARTITION"],
    &["IMPORT", "PARTITION"],
    &["OPTIMIZE", "PARTITION"],
    &["REBUILD", "PARTITION"],
    &["REORGANIZE", "PARTITION"],
    &["REPAIR", "PARTITION"],
    &["TRUNCATE", "PARTITION"],
];

/// What may follow the names of partitions.
const AFTER_PARTITIONS: [&str; 9] = [
    "CHANGED",
    "EXTENDED",
    "FAST",
    "FOR",
    "INTO",
    "MEDIUM",
    "QUICK",
    "TABLESPACE",
    "USE_FRM",
];

/// What follows `ALTER TABLE`.
pub(super) fn alter_table(mut cursor: Cursor<'_>) -> Read<Change> {
    let above = cursor.statement.above(0);
    let mut change = TableChange::new(name(&mut cursor)?);
    let alone = cursor.at;
    let mut clauses = cursor.items()?;
    let single = clauses.len() == 1;
    let last = clauses
        .iter()
        .position(|clause| ON_PARTITIONS.iter().any(|start| clause.is(start)));

    if let Some(last) = last {
        partitions(&clauses.split_off(last + 1))?;
    }

    for clause in clauses {
        self::clause(clause, &mut change)?;
    }

    if let [ColumnChange::Add { column, .. }] = change.columns.as_mut_slice()
        && single
        && cursor.statement.above(alone).is_none()
        && let Some(above) = above
    {
        column.docs = Some(match column.docs.take() {
            Some(beside) => format!("{above}\n{beside}"),
            None => above,
        });
    }

    Ok(Change::Table(change))
}

/// Passes the names of partitions after the first one, and what follows them.
fn partitions(names: &[Cursor<'_>]) -> Read<()> {
    for (at, name) in names.iter().enumerate() {
        let mut name = *name;

        ident(&mut name)?;

        if at + 1 < names.len() || !name.is_any(&AFTER_PARTITIONS) {
            name.finish()?;
        }
    }

    Ok(())
}

/// One of the clauses between commas.
fn clause(mut cursor: Cursor<'_>, change: &mut TableChange) -> Read<()> {
    if SKIPPED.iter().any(|start| cursor.is(start)) {
        return Ok(());
    }

    let docs = cursor.statement.around(cursor.at, cursor.end);

    if cursor.eat(&["ADD"]) {
        return add(cursor, docs, change);
    }

    if cursor.eat(&["DROP"]) {
        return drop_part(cursor, change);
    }

    if cursor.eat(&["RENAME"]) {
        return rename(cursor, change);
    }

    if cursor.eat(&["ALTER"]) {
        return alter_column(cursor, change);
    }

    let changed = cursor.eat(&["CHANGE"]);

    if changed || cursor.eat(&["MODIFY"]) {
        cursor.eat(&["COLUMN"]);

        let mut from = cursor;
        let from = ident(&mut from)?;

        cursor.at += usize::from(changed);

        let (column, place) = column(cursor, &mut change.keys)?;

        change.columns.push(ColumnChange::Restate {
            from,
            column,
            place,
        });

        return Ok(());
    }

    options(cursor, change)
}

/// What follows `ADD`: a key, a column, or several of either in parentheses.
fn add(mut cursor: Cursor<'_>, docs: Option<String>, change: &mut TableChange) -> Read<()> {
    if is_table_key(&cursor) {
        change.keys.push(table_key(cursor)?);

        return Ok(());
    }

    cursor.eat(&["COLUMN"]);

    if cursor.peek() == Some(&Token::LParen) {
        let items = cursor.parens()?.items()?;

        cursor.finish()?;

        for item in items {
            if is_table_key(&item) {
                change.keys.push(table_key(item)?);
            } else {
                let (column, place) = column(item, &mut change.keys)?;

                change.columns.push(ColumnChange::Add { column, place });
            }
        }

        return Ok(());
    }

    let (mut column, place) = column(cursor, &mut change.keys)?;

    column.docs = docs;
    change.columns.push(ColumnChange::Add { column, place });

    Ok(())
}

/// What follows `DROP`.
fn drop_part(mut cursor: Cursor<'_>, change: &mut TableChange) -> Read<()> {
    let key = if cursor.eat(&["PRIMARY", "KEY"]) {
        DroppedKey::Primary
    } else if cursor.eat_any(&["INDEX", "KEY"]) {
        DroppedKey::Index(ident(&mut cursor)?)
    } else if cursor.eat(&["FOREIGN", "KEY"]) {
        DroppedKey::Foreign(ident(&mut cursor)?)
    } else if cursor.eat(&["CHECK"]) {
        DroppedKey::Check(ident(&mut cursor)?)
    } else if cursor.eat(&["CONSTRAINT"]) {
        DroppedKey::Constraint(ident(&mut cursor)?)
    } else {
        cursor.eat(&["COLUMN"]);
        change.columns.push(ColumnChange::Drop(ident(&mut cursor)?));
        cursor.eat_any(&["CASCADE", "RESTRICT"]);

        return cursor.finish();
    };

    change.drops.push(key);

    cursor.finish()
}

/// What follows `RENAME`.
fn rename(mut cursor: Cursor<'_>, change: &mut TableChange) -> Read<()> {
    let column = cursor.eat(&["COLUMN"]);

    if column || cursor.eat_any(&["INDEX", "KEY"]) {
        let from = ident(&mut cursor)?;

        cursor.expect(&["TO"])?;

        let to = ident(&mut cursor)?;

        if column {
            change.columns.push(ColumnChange::Rename { from, to });
        } else {
            change.renames.push((from, to));
        }
    } else {
        if !cursor.eat_any(&["TO", "AS"]) {
            cursor.eat_token(&Token::Eq);
        }

        change.to = Some(name(&mut cursor)?);
    }

    cursor.finish()
}

/// What follows `ALTER` for a column.
fn alter_column(mut cursor: Cursor<'_>, change: &mut TableChange) -> Read<()> {
    cursor.eat(&["COLUMN"]);

    let name = ident(&mut cursor)?;
    let edit = if cursor.eat(&["SET", "DEFAULT"]) {
        let (supplied, value) = default_value(cursor)?;

        ColumnEdit::Supplied(supplied, value)
    } else if cursor.eat(&["DROP", "DEFAULT"]) {
        cursor.finish()?;

        ColumnEdit::Unsupplied(Supplied::Default)
    } else {
        cursor.expect(&["SET"])?;

        return if cursor.eat_any(&["VISIBLE", "INVISIBLE"]) {
            cursor.finish()
        } else {
            Err(Unread)
        };
    };

    change.columns.push(ColumnChange::Edit { name, edit });

    Ok(())
}

/// Options of the table, and how the server is to change it, up to the end.
fn options(mut cursor: Cursor<'_>, change: &mut TableChange) -> Read<()> {
    while !cursor.is_done() {
        if cursor.eat(&["CONVERT", "TO"]) {
            if is_binary(cursor)? {
                return Err(Unread);
            }

            change.converts = true;
        }

        if cursor.eat_any(&["ALGORITHM", "LOCK"]) {
            value(&mut cursor)?;
        } else if !table_option(&mut cursor, &mut change.comment)? && !partitioning(&mut cursor)? {
            return Err(Unread);
        }
    }

    Ok(())
}

/// Whether the character set at `cursor` turns text into bytes, or may be one
/// that does as the database's own.
fn is_binary(mut cursor: Cursor<'_>) -> Read<bool> {
    if !cursor.eat(&["CHARACTER", "SET"]) {
        cursor.expect(&["CHARSET"])?;
    }

    let set = value(&mut cursor)?;

    Ok(is(set, "binary") || is(set, "default"))
}

/// What follows `CREATE` for an index: `[UNIQUE] INDEX name ON table (..)`.
pub(super) fn create_index(mut cursor: Cursor<'_>) -> Read<Change> {
    let (index, kind) = index_head(&mut cursor)?;

    cursor.expect(&["ON"])?;

    let table = name(&mut cursor)?;
    let key = index_key(cursor, Some(index.ok_or(Unread)?), kind)?;

    Ok(Change::Table(TableChange {
        keys: vec![key],
        ..TableChange::new(table)
    }))
}

/// What follows `DROP INDEX`: `name ON table`.
pub(super) fn drop_index(mut cursor: Cursor<'_>) -> Read<Change> {
    let index = ident(&mut cursor)?;

    cursor.expect(&["ON"])?;

    let table = name(&mut cursor)?;

    while cursor.eat_any(&["ALGORITHM", "LOCK"]) {
        value(&mut cursor)?;
    }

    cursor.finish()?;

    Ok(Change::Table(TableChange {
        drops: vec![DroppedKey::Index(index)],
        ..TableChange::new(table)
    }))
}
