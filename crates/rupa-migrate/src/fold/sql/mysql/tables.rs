//! `CREATE TABLE`.

use sqlparser::tokenizer::Token;

use super::columns::column;
use super::keys::{is_table_key, table_key};
use super::options::{partitioning, table_option};
use super::read::Lifetime;
use super::tokens::name;
use crate::fold::names::Qualified;
use crate::fold::sql::asides::TEMPORARY;
use crate::fold::sql::change::{Called, Change, NewTable};
use crate::fold::sql::cursor::{Cursor, Read, Unread};
use crate::fold::sql::whole::CopiedTable;

/// What follows `CREATE TABLE`. A temporary table lives beside the schema,
/// whatever it holds.
pub(super) fn create_table(mut cursor: Cursor<'_>, lifetime: Lifetime) -> Read<Change> {
    let docs = cursor.statement.above(0);
    let if_not_exists = cursor.eat(&["IF", "NOT", "EXISTS"]);
    let name = name(&mut cursor)?;

    if lifetime == Lifetime::Temporary {
        return Ok(Change::CreateAside {
            name: Qualified {
                schema: Some(TEMPORARY.to_owned()),
                ..name
            },
            called: Called::nothing(),
        });
    }

    if let Some(like) = copied(cursor)? {
        return Ok(Change::CopyTable(CopiedTable {
            name,
            if_not_exists,
            like,
            docs,
        }));
    }

    let mut columns = Vec::new();
    let mut keys = Vec::new();
    let mut comment = None;

    for item in cursor.parens()?.items()? {
        if is_table_key(&item) {
            keys.push(table_key(item)?);
        } else {
            let (column, place) = column(item, &mut keys)?;

            if place.is_some() {
                return Err(Unread);
            }

            columns.push(column);
        }
    }

    while !cursor.is_done() {
        cursor.eat_token(&Token::Comma);

        if !table_option(&mut cursor, &mut comment)? && !partitioning(&mut cursor)? {
            return Err(Unread);
        }
    }

    Ok(Change::CreateTable(NewTable {
        name,
        if_not_exists,
        columns,
        keys,
        comment: comment.flatten(),
        docs,
    }))
}

/// The table of `LIKE table`, in parentheses or not, if that is what comes
/// next.
fn copied(cursor: Cursor<'_>) -> Read<Option<Qualified>> {
    let mut like = if cursor.peek() == Some(&Token::LParen) {
        let mut rest = cursor;
        let inner = rest.parens()?;

        if inner.is(&["LIKE"]) {
            rest.finish()?;
        }

        inner
    } else {
        cursor
    };

    if !like.eat(&["LIKE"]) {
        return Ok(None);
    }

    let table = name(&mut like)?;

    like.finish()?;

    Ok(Some(table))
}
