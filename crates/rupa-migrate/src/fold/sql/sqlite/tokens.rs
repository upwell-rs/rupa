//! SQLite's names.

use sqlparser::tokenizer::Token;

use crate::fold::names::Qualified;
use crate::fold::sql::asides::TEMPORARY;
use crate::fold::sql::cursor::{Cursor, Read, Unread, qualified};
use crate::fold::sqlite::is_reserved;

/// The database a connection opened, as opposed to one it attached.
const MAIN: &str = "main";

/// A name of anything, which may be written as a string.
pub(super) fn ident(cursor: &mut Cursor<'_>) -> Read<String> {
    match cursor.next()? {
        Token::Word(word) if word.quote_style.is_some() || !is_reserved(&word.value) => {
            Ok(word.value.clone())
        }
        Token::SingleQuotedString(name) => Ok(name.clone()),
        _ => Err(Unread),
    }
}

/// Whether the name `token` is written as a string can be.
pub(super) fn may_be_text(token: &Token) -> bool {
    match token {
        Token::Word(word) => word.quote_style == Some('"'),
        Token::SingleQuotedString(_) => true,
        _ => false,
    }
}

/// The name of a table, a view, an index or a trigger, with its database if
/// one is given. What an attached one holds isn't known.
pub(super) fn name(cursor: &mut Cursor<'_>) -> Read<Qualified> {
    let first = ident(cursor)?;

    if !cursor.eat_token(&Token::Period) {
        return Ok(qualified(None, first));
    }

    let schema = if first.eq_ignore_ascii_case(MAIN) {
        MAIN
    } else if first.eq_ignore_ascii_case("temp") {
        TEMPORARY
    } else {
        return Err(Unread);
    };

    Ok(qualified(Some(schema.to_owned()), ident(cursor)?))
}

/// `ident, ident` in parentheses.
pub(super) fn idents(cursor: &mut Cursor<'_>) -> Read<Vec<String>> {
    cursor
        .parens()?
        .items()?
        .into_iter()
        .map(|mut item| {
            let name = ident(&mut item)?;

            item.finish()?;

            Ok(name)
        })
        .collect()
}
