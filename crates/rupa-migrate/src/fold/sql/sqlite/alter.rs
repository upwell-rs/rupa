//! `ALTER TABLE`, which does one thing at a time.

use super::columns::column;
use super::keys::Key;
use super::tokens::{ident, name};
use crate::fold::sql::change::{AlterTable, Change, NewName, TableEdit};
use crate::fold::sql::cursor::{Cursor, Read, Unread};
use crate::fold::types::Drops;

/// What follows `ALTER TABLE`.
pub(super) fn alter_table(mut cursor: Cursor<'_>) -> Read<Change> {
    let name = name(&mut cursor)?;
    let edit = if cursor.is(&["ADD"]) {
        add(cursor)?
    } else if cursor.eat(&["DROP"]) {
        cursor.eat(&["COLUMN"]);

        let name = ident(&mut cursor)?;

        cursor.finish()?;

        TableEdit::DropColumn {
            name,
            if_exists: false,
            drops: Drops::Alone,
        }
    } else {
        cursor.expect(&["RENAME"])?;

        rename(cursor)?
    };

    Ok(Change::AlterTable(AlterTable {
        name,
        if_exists: false,
        edits: vec![edit],
    }))
}

/// `ADD [COLUMN] column`. The lines above the statement are the column's
/// docs, unless it has some of its own.
fn add(mut cursor: Cursor<'_>) -> Read<TableEdit> {
    let above = cursor.statement.above(0);
    let around = cursor.statement.around(cursor.at, cursor.end);
    let alone = cursor.statement.above(cursor.at).is_some();
    let mut written = Vec::new();

    cursor.expect(&["ADD"])?;
    cursor.eat(&["COLUMN"]);

    let mut column = column(cursor, &mut written)?.new;
    let keys = written
        .into_iter()
        .map(|key| match key {
            Key::Other(key) => Ok(key),
            Key::Primary { .. } | Key::Unique(_) => Err(Unread),
        })
        .collect::<Read<Vec<_>>>()?;

    column.docs = match (above.filter(|_| !alone), around) {
        (Some(above), Some(beside)) => Some(format!("{above}\n{beside}")),
        (above, beside) => above.or(beside),
    };

    Ok(TableEdit::AddColumn {
        column,
        keys,
        if_not_exists: false,
    })
}

/// What follows `RENAME`.
fn rename(mut cursor: Cursor<'_>) -> Read<TableEdit> {
    let edit = if cursor.eat(&["TO"]) {
        TableEdit::Rename(NewName::Name(ident(&mut cursor)?))
    } else {
        cursor.eat(&["COLUMN"]);

        let from = ident(&mut cursor)?;

        cursor.expect(&["TO"])?;

        TableEdit::RenameColumn {
            from,
            to: ident(&mut cursor)?,
        }
    };

    cursor.finish()?;

    Ok(edit)
}
