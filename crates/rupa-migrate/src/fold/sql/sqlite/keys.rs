//! Keys and checks, of a table or a column, and which of them SQLite keeps.

use sqlparser::tokenizer::Token;

use super::columns::Column;
use super::tokens::{ident, may_be_text};
use crate::Supplied;
use crate::fold::names::Qualified;
use crate::fold::sql::change::{BaseType, NewKey, References, Rule};
use crate::fold::sql::cursor::{Cursor, Read, Unread, qualified};

/// The type of a column that can stand for the rowid.
const INTEGER: &str = "INTEGER";

/// A key or check as it is written.
#[derive(Debug)]
pub(super) enum Key {
    Primary {
        parts: Vec<KeyPart>,
        /// Whether an integer it is over can stand for the rowid.
        rowid: bool,
    },
    Unique(Vec<KeyPart>),
    /// One without an index.
    Other(NewKey),
}

/// A column of a key, and the collation the key gives it.
#[derive(Debug, Clone)]
pub(super) struct KeyPart {
    pub(super) column: String,
    collation: Option<String>,
    /// Whether it is in quotes that SQLite also takes for those of a string.
    pub(super) may_be_text: bool,
}

impl KeyPart {
    pub(super) fn of(column: &str) -> Self {
        Self {
            column: column.to_owned(),
            collation: None,
            may_be_text: false,
        }
    }

    /// The part up to the end of `cursor`, unless it is an expression. SQLite
    /// takes a column in parentheses for the column.
    pub(super) fn read(mut cursor: Cursor<'_>) -> Read<Self> {
        let mut part = if cursor.peek() == Some(&Token::LParen) {
            Self::read(cursor.parens()?)?
        } else {
            Self {
                may_be_text: cursor.peek().is_some_and(may_be_text),
                column: ident(&mut cursor)?,
                collation: None,
            }
        };

        while cursor.eat(&["COLLATE"]) {
            part.collation = Some(ident(&mut cursor)?);
        }

        cursor.eat_any(&["ASC", "DESC"]);
        cursor.finish()?;

        Ok(part)
    }
}

/// What a table keeps its rows by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Storage {
    Rowid,
    /// Its primary key, as it is `WITHOUT ROWID`.
    Key,
}

/// Whether a key or check of the table comes next, rather than a column.
pub(super) fn is_table_key(cursor: &Cursor<'_>) -> bool {
    cursor.is_any(&["CONSTRAINT", "PRIMARY", "UNIQUE", "FOREIGN", "CHECK"])
}

/// The keys and checks of the table up to the end, which need no comma between
/// them.
pub(super) fn table_keys(mut cursor: Cursor<'_>, keys: &mut Vec<Key>) -> Read<()> {
    while !cursor.is_done() {
        if cursor.eat(&["CONSTRAINT"]) {
            ident(&mut cursor)?;
        } else if cursor.eat(&["PRIMARY", "KEY"]) {
            let mut inner = cursor.parens()?;

            if inner.ends(&["AUTOINCREMENT"]) {
                inner.end -= 1;
            }

            keys.push(Key::Primary {
                parts: parts(inner)?,
                rowid: true,
            });
            on_conflict(&mut cursor)?;
        } else if cursor.eat(&["UNIQUE"]) {
            keys.push(Key::Unique(parts(cursor.parens()?)?));
            on_conflict(&mut cursor)?;
        } else if cursor.eat(&["FOREIGN", "KEY"]) {
            let columns = cursor.list(ident)?;
            let references = references(&mut cursor)?;

            deferral(&mut cursor)?;
            keys.push(Key::Other(NewKey {
                columns,
                ..NewKey::new(None, Rule::Foreign(references))
            }));
        } else {
            keys.push(Key::Other(check(&mut cursor)?));
        }
    }

    Ok(())
}

fn parts(cursor: Cursor<'_>) -> Read<Vec<KeyPart>> {
    cursor.items()?.into_iter().map(KeyPart::read).collect()
}

/// `CHECK (condition)`.
pub(super) fn check(cursor: &mut Cursor<'_>) -> Read<NewKey> {
    cursor.expect(&["CHECK"])?;

    let text = cursor.parens()?.rest().to_owned();

    on_conflict(cursor)?;

    Ok(NewKey::new(None, Rule::Check(text)))
}

/// `REFERENCES table [(columns)]` and what a change of them does. The table is
/// one of the same database, and may come later.
pub(super) fn references(cursor: &mut Cursor<'_>) -> Read<References> {
    cursor.expect(&["REFERENCES"])?;

    let table: Qualified = qualified(None, ident(cursor)?);
    let columns = if cursor.peek() == Some(&Token::LParen) {
        cursor.list(ident)?
    } else {
        Vec::new()
    };
    let mut references = References::new(table, columns);

    cursor.actions(&mut references)?;

    while cursor.eat(&["ON", "INSERT"]) {
        cursor.action()?;
        cursor.actions(&mut references)?;
    }

    Ok(references)
}

/// Passes when a foreign key is checked, if that comes next.
pub(super) fn deferral(cursor: &mut Cursor<'_>) -> Read<bool> {
    let found = cursor.eat(&["DEFERRABLE"]) || cursor.eat(&["NOT", "DEFERRABLE"]);

    if found && cursor.eat(&["INITIALLY"]) && !cursor.eat_any(&["DEFERRED", "IMMEDIATE"]) {
        return Err(Unread);
    }

    Ok(found)
}

/// Passes `ON CONFLICT` and what it does, if it comes next.
pub(super) fn on_conflict(cursor: &mut Cursor<'_>) -> Read<()> {
    if cursor.eat(&["ON", "CONFLICT"])
        && !cursor.eat_any(&["ABORT", "FAIL", "IGNORE", "REPLACE", "ROLLBACK"])
    {
        return Err(Unread);
    }

    Ok(())
}

/// The keys SQLite makes of `written`, for the table of `columns`. A lone
/// `INTEGER` key is the rowid. Of two over the same columns that compare them
/// alike it makes one, the primary key if one of them is.
pub(super) fn keys_of(
    written: Vec<Key>,
    columns: &mut [Column],
    storage: Storage,
) -> Read<Vec<NewKey>> {
    let mut keys: Vec<NewKey> = Vec::with_capacity(written.len());
    let mut made: Vec<(Vec<(usize, String)>, usize)> = Vec::new();
    let mut primaries = 0;

    for key in written {
        let (parts, rule, rowid) = match key {
            Key::Primary { parts, rowid } => (parts, Rule::Primary, rowid),
            Key::Unique(parts) => (parts, Rule::Unique, false),
            Key::Other(mut other) => {
                for name in &mut other.columns {
                    name.clone_from(&columns[position(columns, name)?].new.name);
                }

                keys.push(other);

                continue;
            }
        };
        let over = parts
            .into_iter()
            .map(|part| compared(columns, part))
            .collect::<Read<Vec<_>>>()?;
        let names = over
            .iter()
            .map(|(at, _)| columns[*at].new.name.clone())
            .collect();
        let new = NewKey {
            columns: names,
            ..NewKey::new(None, rule)
        };

        if repeats(&over) {
            return Err(Unread);
        }

        if new.rule == Rule::Primary {
            primaries += 1;
        }

        if let [(at, _)] = over.as_slice()
            && rowid
            && storage == Storage::Rowid
            && matches!(&columns[*at].new.ty.base, BaseType::BuiltIn(name) if name == INTEGER)
        {
            columns[*at].new.supplied = Some(Supplied::Identity);
            keys.push(new);

            continue;
        }

        match made.iter().find(|(own, _)| *own == over) {
            Some((_, at)) if new.rule == Rule::Primary => keys[*at].rule = Rule::Primary,
            Some(_) => {}
            None => {
                made.push((over, keys.len()));
                keys.push(new);
            }
        }
    }

    if primaries > 1 || (primaries == 0 && storage == Storage::Key) {
        return Err(Unread);
    }

    Ok(keys)
}

/// The column of `part`, and what compares its text.
fn compared(columns: &[Column], part: KeyPart) -> Read<(usize, String)> {
    let at = position(columns, &part.column)?;
    let own = columns[at].collation.as_deref();
    let collation = part.collation.as_deref().or(own).unwrap_or("binary");

    Ok((at, collation.to_ascii_lowercase()))
}

/// Whether a column comes twice in `parts`.
fn repeats(parts: &[(usize, String)]) -> bool {
    parts
        .iter()
        .enumerate()
        .any(|(at, (column, _))| parts[..at].iter().any(|(own, _)| own == column))
}

fn position(columns: &[Column], name: &str) -> Read<usize> {
    columns
        .iter()
        .position(|column| column.new.name.eq_ignore_ascii_case(name))
        .ok_or(Unread)
}
