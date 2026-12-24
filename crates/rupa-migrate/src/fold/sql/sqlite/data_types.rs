//! Types, which SQLite reports as they are written.

use sqlparser::tokenizer::Token;

use super::tokens::ident;
use crate::fold::sql::change::{BaseType, DataType};
use crate::fold::sql::cursor::{Cursor, Read, Unread};

/// The types SQLite reports in upper case, whatever case they are written in.
const STANDARD: [&str; 6] = ["ANY", "BLOB", "INT", "INTEGER", "REAL", "TEXT"];

/// The type that comes next: words, and at most two numbers after them. A
/// column without one is unreadable, since nothing says what it holds.
pub(super) fn data_type(cursor: &mut Cursor<'_>) -> Read<DataType> {
    let start = cursor.at;

    while !cursor.is(&["GENERATED", "ALWAYS"]) {
        let mut ahead = *cursor;

        if ident(&mut ahead).is_err() {
            break;
        }

        *cursor = ahead;
    }

    if cursor.at == start {
        return Err(Unread);
    }

    let mut first = cursor.slice(start, cursor.at);
    let quoted = first.word_ahead(0).is_none();
    let words = cursor.at - start;

    if cursor.peek() == Some(&Token::LParen) {
        let sizes = cursor.parens()?.items()?;

        if !matches!(sizes.len(), 1 | 2) {
            return Err(Unread);
        }

        for mut size in sizes {
            number(&mut size)?;
            size.finish()?;
        }
    }

    let written = match (quoted, cursor.at - start) {
        (true, 1) => ident(&mut first)?,
        (true, _) => return Err(Unread),
        (false, _) => cursor.text_since(start).to_owned(),
    };
    let standard = STANDARD
        .iter()
        .find(|own| words == 1 && own.eq_ignore_ascii_case(&written));

    Ok(DataType {
        base: BaseType::BuiltIn(standard.map_or(written, |own| (*own).to_owned())),
        array: false,
    })
}

/// Passes a number, which may have a sign.
pub(super) fn number(cursor: &mut Cursor<'_>) -> Read<()> {
    if !cursor.eat_token(&Token::Plus) {
        cursor.eat_token(&Token::Minus);
    }

    match cursor.next()? {
        Token::Number(..) | Token::HexStringLiteral(_) => Ok(()),
        _ => Err(Unread),
    }
}
