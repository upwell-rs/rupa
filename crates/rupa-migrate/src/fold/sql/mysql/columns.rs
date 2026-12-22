//! A column with its attributes and keys.

use sqlparser::tokenizer::Token;

use super::data_types::data_type;
use super::keys::check;
use super::options::character_set;
use super::tokens::{ident, text};
use crate::Supplied;
use crate::fold::parts::Value;
use crate::fold::sql::change::{NewColumn, NewKey, Rule};
use crate::fold::sql::cursor::{Cursor, Read, Unread};
use crate::fold::sql::whole::ColumnPlace;

/// The keywords that end a default.
const AFTER_DEFAULT: [&str; 22] = [
    "AFTER",
    "AUTO_INCREMENT",
    "CHECK",
    "COLLATE",
    "COLUMN_FORMAT",
    "COMMENT",
    "CONSTRAINT",
    "DEFAULT",
    "ENGINE_ATTRIBUTE",
    "FIRST",
    "INVISIBLE",
    "KEY",
    "NOT",
    "NULL",
    "ON",
    "PRIMARY",
    "REFERENCES",
    "SECONDARY_ENGINE_ATTRIBUTE",
    "SRID",
    "STORAGE",
    "UNIQUE",
    "VISIBLE",
];

/// Attributes with a value that change nothing a schema holds.
const SKIPPED: [&str; 5] = [
    "COLUMN_FORMAT",
    "ENGINE_ATTRIBUTE",
    "SECONDARY_ENGINE_ATTRIBUTE",
    "SRID",
    "STORAGE",
];

/// A column, up to the end, and where it goes. Its keys and checks go to
/// `keys`.
pub(super) fn column(
    mut cursor: Cursor<'_>,
    keys: &mut Vec<NewKey>,
) -> Read<(NewColumn, Option<ColumnPlace>)> {
    let docs = cursor.statement.around(cursor.at, cursor.end);
    let name = ident(&mut cursor)?;
    let declared = data_type(&mut cursor)?;
    let mut column = NewColumn {
        docs,
        ..NewColumn::new(name, declared.ty)
    };
    let mut unique = declared.serial;
    let mut primary = false;

    if declared.serial {
        count(&mut column);
    }

    while !cursor.is_done() {
        if let Some(place) = place(&mut cursor)? {
            cursor.finish()?;
            push_keys(&column, unique, primary, keys);

            return Ok((column, Some(place)));
        }

        if cursor.eat(&["UNIQUE"]) {
            cursor.eat(&["KEY"]);
            unique = true;
        } else if cursor.eat(&["PRIMARY", "KEY"]) || cursor.eat(&["KEY"]) {
            primary = true;
        } else if cursor.eat(&["SERIAL", "DEFAULT", "VALUE"]) {
            count(&mut column);
            unique = true;
        } else if cursor.is_any(&["CONSTRAINT", "CHECK"]) {
            keys.push(check(&mut cursor)?);
        } else {
            attribute(&mut cursor, &mut column)?;
        }
    }

    push_keys(&column, unique, primary, keys);

    Ok((column, None))
}

/// Adds the keys `column` is written with. The server makes one of each kind,
/// however often it is asked for.
fn push_keys(column: &NewColumn, unique: bool, primary: bool, keys: &mut Vec<NewKey>) {
    let columns = || vec![column.name.clone()];

    if primary {
        keys.push(NewKey {
            columns: columns(),
            ..NewKey::new(None, Rule::Primary)
        });
    }

    if unique {
        keys.push(NewKey::new(
            None,
            Rule::Indexed(super::keys::unique(columns())),
        ));
    }
}

/// Makes `column` count its rows.
fn count(column: &mut NewColumn) {
    column.nullable = false;
    column.supplied = Some(Supplied::Identity);
    column.value = Value::Unsaid;
}

/// One attribute of `column` that is no key. The last of several wins.
fn attribute(cursor: &mut Cursor<'_>, column: &mut NewColumn) -> Read<()> {
    if cursor.eat(&["NOT", "NULL"]) {
        column.nullable = false;
    } else if cursor.eat(&["NULL"]) {
        column.nullable = true;
    } else if cursor.eat(&["DEFAULT"]) {
        let start = cursor.at;

        cursor.expression(|cursor| cursor.is_any(&AFTER_DEFAULT))?;
        (column.supplied, column.value) = default_value(cursor.slice(start, cursor.at))?;
    } else if cursor.eat(&["AUTO_INCREMENT"]) {
        count(column);
    } else if cursor.eat(&["COMMENT"]) {
        column.comment = text(cursor)?;
    } else if cursor.eat(&["ON", "UPDATE"]) {
        cursor.next()?;
        cursor.skip_parens()?;
    } else if cursor.is(&["GENERATED", "ALWAYS"]) || cursor.is(&["AS"]) {
        cursor.eat(&["GENERATED", "ALWAYS"]);
        cursor.expect(&["AS"])?;

        let expression = cursor.parens()?.rest().to_owned();

        cursor.eat_any(&["VIRTUAL", "STORED"]);
        column.supplied = Some(Supplied::Computed);
        column.value = Value::Expression(expression);
    } else if cursor.eat_any(&SKIPPED) {
        super::tokens::value(cursor)?;
    } else if !cursor.eat_any(&["VISIBLE", "INVISIBLE"]) && !character_set(cursor)? {
        return Err(Unread);
    }

    Ok(())
}

/// What the default up to the end supplies. A `NULL` supplies nothing, in
/// parentheses or not.
pub(super) fn default_value(cursor: Cursor<'_>) -> Read<(Option<Supplied>, Value)> {
    if cursor.is_done() {
        return Err(Unread);
    }

    if is_null(cursor) {
        return Ok((None, Value::Null));
    }

    Ok((
        Some(Supplied::Default),
        Value::Expression(cursor.rest().to_owned()),
    ))
}

fn is_null(mut cursor: Cursor<'_>) -> bool {
    if cursor.peek() == Some(&Token::LParen) {
        return cursor.parens().is_ok_and(is_null) && cursor.is_done();
    }

    cursor.eat(&["NULL"]) && cursor.is_done()
}

/// `FIRST` or `AFTER column`, if one comes next.
fn place(cursor: &mut Cursor<'_>) -> Read<Option<ColumnPlace>> {
    Ok(if cursor.eat(&["FIRST"]) {
        Some(ColumnPlace::First)
    } else if cursor.eat(&["AFTER"]) {
        Some(ColumnPlace::After(ident(cursor)?))
    } else {
        None
    })
}
