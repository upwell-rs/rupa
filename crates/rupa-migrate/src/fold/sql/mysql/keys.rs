//! Keys, indexes and checks, of a table or added to one.

use sqlparser::tokenizer::Token;

use super::data_types::number;
use super::tokens::{ident, name, value};
use crate::DatabaseIndexPart;
use crate::fold::sql::change::{NewKey, References, Rule};
use crate::fold::sql::cursor::{Cursor, Read, Unread};
use crate::fold::sql::whole::IndexKey;

/// The options of an index with a value, which change nothing a schema holds.
const OPTIONS: [&str; 6] = [
    "USING",
    "TYPE",
    "KEY_BLOCK_SIZE",
    "COMMENT",
    "ENGINE_ATTRIBUTE",
    "SECONDARY_ENGINE_ATTRIBUTE",
];

/// Whether a key or check of the table comes next, rather than a column. All
/// of these words need quotes to be the name of one.
pub(super) fn is_table_key(cursor: &Cursor<'_>) -> bool {
    cursor.is_any(&[
        "CONSTRAINT",
        "PRIMARY",
        "UNIQUE",
        "KEY",
        "INDEX",
        "FULLTEXT",
        "SPATIAL",
        "FOREIGN",
        "CHECK",
    ])
}

/// The unique index a column alone is written with.
pub(super) fn unique(columns: Vec<String>) -> IndexKey {
    IndexKey {
        unique: true,
        parts: columns.into_iter().map(DatabaseIndexPart::Column).collect(),
        unserving: Vec::new(),
    }
}

/// A key or check of the table, up to the end.
pub(super) fn table_key(mut cursor: Cursor<'_>) -> Read<NewKey> {
    if cursor.is_any(&["KEY", "INDEX", "FULLTEXT", "SPATIAL"]) {
        return index(cursor);
    }

    let mut ahead = cursor;
    let constraint = constraint_name(&mut ahead)?;

    if ahead.is(&["CHECK"]) {
        let key = check(&mut cursor)?;

        cursor.finish()?;

        return Ok(key);
    }

    if ahead.is(&["UNIQUE"]) {
        let key = index(ahead)?;

        return Ok(NewKey {
            name: key.name.or(constraint),
            ..key
        });
    }

    if ahead.eat(&["PRIMARY", "KEY"]) {
        return primary(ahead);
    }

    ahead.expect(&["FOREIGN", "KEY"])?;

    foreign(ahead, constraint)
}

/// `CONSTRAINT` and the name after it, if there is one.
fn constraint_name(cursor: &mut Cursor<'_>) -> Read<Option<String>> {
    let named =
        cursor.eat(&["CONSTRAINT"]) && !cursor.is_any(&["PRIMARY", "UNIQUE", "FOREIGN", "CHECK"]);

    if named {
        ident(cursor).map(Some)
    } else {
        Ok(None)
    }
}

/// `[CONSTRAINT [name]] CHECK (condition) [[NOT] ENFORCED]`.
pub(super) fn check(cursor: &mut Cursor<'_>) -> Read<NewKey> {
    let name = constraint_name(cursor)?;

    cursor.expect(&["CHECK"])?;

    let text = cursor.parens()?.rest().to_owned();

    if !cursor.eat(&["NOT", "ENFORCED"]) {
        cursor.eat(&["ENFORCED"]);
    }

    Ok(NewKey::new(name, Rule::Check(text)))
}

/// What follows `PRIMARY KEY`, whose name the server ignores.
fn primary(mut cursor: Cursor<'_>) -> Read<NewKey> {
    if !is_nameless(&cursor) {
        ident(&mut cursor)?;
    }

    options(&mut cursor)?;

    let columns = cursor.list(ident)?;

    options(&mut cursor)?;
    cursor.finish()?;

    Ok(NewKey {
        columns,
        ..NewKey::new(None, Rule::Primary)
    })
}

/// An index with the words before it, up to the end, or up to the `ON` that
/// names its table.
fn index(mut cursor: Cursor<'_>) -> Read<NewKey> {
    let (name, kind) = index_head(&mut cursor)?;

    index_key(cursor, name, kind)
}

/// What sort of index a statement makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum IndexKind {
    Plain,
    Unique,
    /// Of words, which no foreign key can use and which holds whole columns.
    Words,
    /// Of shapes, which no foreign key can use.
    Shapes,
}

/// The kind and name of an index, and how it is stored.
pub(super) fn index_head(cursor: &mut Cursor<'_>) -> Read<(Option<String>, IndexKind)> {
    let kind = if cursor.eat(&["UNIQUE"]) {
        IndexKind::Unique
    } else if cursor.eat(&["FULLTEXT"]) {
        IndexKind::Words
    } else if cursor.eat(&["SPATIAL"]) {
        IndexKind::Shapes
    } else {
        IndexKind::Plain
    };

    cursor.eat_any(&["INDEX", "KEY"]);

    let name = if is_nameless(cursor) {
        None
    } else {
        Some(ident(cursor)?)
    };

    options(cursor)?;

    Ok((name, kind))
}

/// Whether an index has no name at `cursor`, where that would come. `TYPE`
/// is one there, though it stands for `USING` after it.
fn is_nameless(cursor: &Cursor<'_>) -> bool {
    cursor.peek() == Some(&Token::LParen) || cursor.is(&["USING"])
}

/// The parts of the index `name`, and its options, up to the end.
pub(super) fn index_key(
    mut cursor: Cursor<'_>,
    name: Option<String>,
    kind: IndexKind,
) -> Read<NewKey> {
    let mut parts = Vec::new();
    let mut unserving = Vec::new();

    for item in cursor.parens()?.items()? {
        let (part, descending) = index_part(item)?;
        let part = match part {
            DatabaseIndexPart::Prefix { column, .. } if kind == IndexKind::Words => {
                DatabaseIndexPart::Column(column)
            }
            part => part,
        };

        if let DatabaseIndexPart::Column(column) | DatabaseIndexPart::Prefix { column, .. } = &part
            && (descending || matches!(kind, IndexKind::Words | IndexKind::Shapes))
        {
            unserving.push(column.clone());
        }

        parts.push(part);
    }

    options(&mut cursor)?;
    cursor.finish()?;

    Ok(NewKey::new(
        name,
        Rule::Indexed(IndexKey {
            unique: kind == IndexKind::Unique,
            parts,
            unserving,
        }),
    ))
}

/// One part of an index, up to the end, and whether it is in descending order.
fn index_part(mut cursor: Cursor<'_>) -> Read<(DatabaseIndexPart, bool)> {
    let part = if cursor.peek() == Some(&Token::LParen) {
        DatabaseIndexPart::Expression(cursor.parens()?.rest().to_owned())
    } else {
        let column = ident(&mut cursor)?;

        if cursor.peek() == Some(&Token::LParen) {
            let length = number(&mut cursor.parens()?)?;

            DatabaseIndexPart::Prefix {
                column,
                length: u32::try_from(length).map_err(|_| Unread)?,
            }
        } else {
            DatabaseIndexPart::Column(column)
        }
    };
    let descending = cursor.eat(&["DESC"]);

    cursor.eat(&["ASC"]);
    cursor.finish()?;

    Ok((part, descending))
}

/// What follows `FOREIGN KEY` in the key `name`.
fn foreign(mut cursor: Cursor<'_>, name: Option<String>) -> Read<NewKey> {
    let index = if cursor.peek() == Some(&Token::LParen) {
        None
    } else {
        Some(ident(&mut cursor)?)
    };
    let columns = cursor.list(ident)?;

    cursor.expect(&["REFERENCES"])?;

    let table = super::tokens::name(&mut cursor)?;
    let mut references = References::new(table, cursor.list(ident)?);

    cursor.actions(&mut references)?;
    cursor.finish()?;

    Ok(NewKey {
        columns,
        ..NewKey::new(
            name,
            Rule::Foreign(References {
                index,
                ..references
            }),
        )
    })
}

/// Passes the options of an index, and how the server is to build it.
fn options(cursor: &mut Cursor<'_>) -> Read<()> {
    loop {
        if cursor.eat_any(&OPTIONS) || cursor.eat_any(&["ALGORITHM", "LOCK"]) {
            value(cursor)?;
        } else if cursor.eat(&["WITH", "PARSER"]) {
            name(cursor)?;
        } else if !cursor.eat_any(&["VISIBLE", "INVISIBLE"]) {
            return Ok(());
        }
    }
}
