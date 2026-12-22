//! Which statement comes, by its leading keywords.

use super::alter::{self, alter_table};
use super::programs::{self, alter_program, create_program};
use super::tables::create_table;
use super::tokens::{ident, name, names};
use crate::fold::names::Qualified;
use crate::fold::sql::asides::TEMPORARY;
use crate::fold::sql::change::{Change, Drop};
use crate::fold::sql::cursor::{Cursor, Read, Unread};
use crate::fold::sql::statement::Statement;
use crate::fold::types::Drops;
use sqlparser::tokenizer::Token;

/// Statements that change rows, rights or files, but no schema: a function or
/// trigger they run can't change one either.
const SKIPPED: [&str; 27] = [
    "ANALYZE", "CACHE", "CHECK", "CHECKSUM", "DELETE", "DESC", "DESCRIBE", "DO", "EXPLAIN",
    "FLUSH", "GRANT", "HANDLER", "HELP", "INSERT", "KILL", "LOAD", "OPTIMIZE", "REPAIR", "REPLACE",
    "REVOKE", "SELECT", "SHOW", "TABLE", "TRUNCATE", "UPDATE", "VALUES", "WITH",
];

/// How long a table lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Lifetime {
    Permanent,
    /// As long as the session that made it.
    Temporary,
}

/// What `statement` changes.
pub(in crate::fold::sql) fn read(statement: &Statement<'_>) -> Change {
    change(Cursor::new(statement)).unwrap_or(Change::Unreadable)
}

/// What the statement at `cursor` changes.
pub(super) fn change(mut cursor: Cursor<'_>) -> Read<Change> {
    if cursor.is_any(&SKIPPED) || cursor.peek() == Some(&Token::LParen) {
        return Ok(Change::Nothing);
    }

    if cursor.eat(&["CREATE"]) {
        return create(cursor);
    }

    if cursor.eat(&["ALTER"]) {
        return if cursor.eat(&["TABLE"]) {
            alter_table(cursor)
        } else {
            alter_program(cursor)
        };
    }

    if cursor.eat(&["DROP"]) {
        return drop_kind(cursor);
    }

    if cursor.eat(&["RENAME"]) {
        return rename(cursor);
    }

    Err(Unread)
}

fn create(mut cursor: Cursor<'_>) -> Read<Change> {
    if cursor.eat(&["TEMPORARY"]) {
        cursor.expect(&["TABLE"])?;

        return create_table(cursor, Lifetime::Temporary);
    }

    if cursor.eat(&["TABLE"]) {
        return create_table(cursor, Lifetime::Permanent);
    }

    if cursor.is_any(&["UNIQUE", "FULLTEXT", "SPATIAL", "INDEX"])
        && !cursor.is(&["SPATIAL", "REFERENCE"])
    {
        return alter::create_index(cursor);
    }

    create_program(cursor)
}

fn drop_kind(mut cursor: Cursor<'_>) -> Read<Change> {
    if cursor.eat(&["TEMPORARY"]) {
        cursor.expect(&["TABLE"])?;

        return Ok(Change::DropAsides(dropped(cursor, |own| Qualified {
            schema: Some(TEMPORARY.to_owned()),
            ..own
        })?));
    }

    if cursor.eat_any(&["TABLE", "TABLES"]) {
        return Ok(Change::DropTables(dropped(cursor, |own| own)?));
    }

    if cursor.eat(&["VIEW"]) {
        return Ok(Change::DropAsides(dropped(cursor, |own| own)?));
    }

    if cursor.eat(&["INDEX"]) {
        return alter::drop_index(cursor);
    }

    programs::other(cursor)
}

/// `[IF EXISTS] name, .. [CASCADE | RESTRICT]`, which end in the same, with
/// each name as `kept` makes it.
fn dropped(mut cursor: Cursor<'_>, kept: impl Fn(Qualified) -> Qualified) -> Read<Drop> {
    let if_exists = cursor.eat(&["IF", "EXISTS"]);
    let names = names(&mut cursor)?.into_iter().map(kept).collect();

    cursor.eat_any(&["CASCADE", "RESTRICT"]);
    cursor.finish()?;

    Ok(Drop {
        names,
        if_exists,
        drops: Drops::Alone,
    })
}

/// What follows `RENAME`.
fn rename(mut cursor: Cursor<'_>) -> Read<Change> {
    if cursor.eat(&["USER"]) {
        ident(&mut cursor)?;

        return Ok(Change::Nothing);
    }

    if !cursor.eat_any(&["TABLE", "TABLES"]) {
        return Err(Unread);
    }

    let renamed = cursor
        .items()?
        .into_iter()
        .map(|mut item| {
            let from = name(&mut item)?;

            item.expect(&["TO"])?;

            let to = name(&mut item)?;

            item.finish()?;

            Ok((from, to))
        })
        .collect::<Read<_>>()?;

    Ok(Change::RenameTables(renamed))
}
