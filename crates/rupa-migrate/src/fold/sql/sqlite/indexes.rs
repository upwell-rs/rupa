//! `CREATE INDEX`.

use super::keys::KeyPart;
use super::tokens::{ident, name};
use crate::DatabaseIndexPart;
use crate::database::sqlite::Definition;
use crate::fold::names::Qualified;
use crate::fold::sql::change::{Change, NewIndex, NewPart};
use crate::fold::sql::cursor::{Cursor, Read, Unread};

/// What follows `CREATE`: `[UNIQUE] INDEX [IF NOT EXISTS] name ON table (..)`.
/// The table is in the database the index is given. Expressions are taken as
/// they are from the text the database keeps.
pub(super) fn create_index(mut cursor: Cursor<'_>) -> Read<Change> {
    let unique = cursor.eat(&["UNIQUE"]);

    cursor.expect(&["INDEX"])?;

    let if_not_exists = cursor.eat(&["IF", "NOT", "EXISTS"]);
    let Qualified { schema, name } = name(&mut cursor)?;

    cursor.expect(&["ON"])?;

    let table = Qualified {
        schema,
        name: ident(&mut cursor)?,
    };
    let items = cursor.parens()?.items()?;

    if !cursor.is_done() {
        cursor.expect(&["WHERE"])?;
    }

    let written = Cursor::new(cursor.statement).rest();
    let definition = Definition::parse(written).map_err(|_| Unread)?;

    if items.is_empty() || items.len() != definition.parts.len() {
        return Err(Unread);
    }

    let parts = items
        .into_iter()
        .zip(definition.parts)
        .map(|(item, text)| {
            let (part, may_be_text) = match KeyPart::read(item) {
                Ok(part) => (DatabaseIndexPart::Column(part.column), part.may_be_text),
                Err(Unread) => (DatabaseIndexPart::Expression(text.to_owned()), false),
            };

            NewPart {
                part,
                label: None,
                may_be_text,
            }
        })
        .collect();

    Ok(Change::CreateIndex(NewIndex {
        name: Some(name),
        table,
        unique,
        if_not_exists,
        parts,
        included: Vec::new(),
        predicate: definition.predicate.map(str::to_owned),
    }))
}
