//! `CREATE TABLE`.

use sqlparser::tokenizer::Token;

use super::columns::column;
use super::keys::{Key, Storage, is_table_key, keys_of, table_keys};
use super::read::aside;
use super::tokens::name;
use crate::fold::sql::asides::TEMPORARY;
use crate::fold::sql::change::{Change, NewTable};
use crate::fold::sql::cursor::{Cursor, Read, Unread};

/// How long a table or view lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Lifetime {
    Permanent,
    /// As long as the connection that made it.
    Temporary,
}

/// What follows `CREATE TABLE`. A temporary table lives beside the schema,
/// whatever it holds.
pub(super) fn create_table(mut cursor: Cursor<'_>, lifetime: Lifetime) -> Read<Change> {
    let docs = cursor.statement.above(0);
    let if_not_exists = cursor.eat(&["IF", "NOT", "EXISTS"]);
    let name = name(&mut cursor)?;

    if lifetime == Lifetime::Temporary || name.schema.as_deref() == Some(TEMPORARY) {
        return Ok(aside(name, Lifetime::Temporary));
    }

    let mut columns = Vec::new();
    let mut keys: Vec<Key> = Vec::new();
    let mut ended = false;

    for item in cursor.parens()?.items()? {
        if is_table_key(&item) {
            table_keys(item, &mut keys)?;
            ended = true;
        } else if ended {
            return Err(Unread);
        } else {
            columns.push(column(item, &mut keys)?);
        }
    }

    let storage = storage(cursor)?;
    let keys = keys_of(keys, &mut columns, storage)?;

    Ok(Change::CreateTable(NewTable {
        name,
        if_not_exists,
        columns: columns.into_iter().map(|column| column.new).collect(),
        keys,
        comment: None,
        docs,
    }))
}

/// The options after the columns, up to the end.
fn storage(mut cursor: Cursor<'_>) -> Read<Storage> {
    let mut storage = Storage::Rowid;

    while !cursor.is_done() {
        if cursor.eat(&["WITHOUT", "ROWID"]) {
            storage = Storage::Key;
        } else {
            cursor.expect(&["STRICT"])?;
        }

        if !cursor.is_done() && !cursor.eat_token(&Token::Comma) {
            return Err(Unread);
        }
    }

    Ok(storage)
}
