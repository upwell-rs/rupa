//! MySQL's tokens and names.

use std::any::TypeId;

use sqlparser::dialect::{Dialect, MySqlDialect};
use sqlparser::tokenizer::Token;

use crate::fold::names::Qualified;
use crate::fold::sql::cursor::{Cursor, Read, Unread, qualified};

/// The words of `sqlparser`'s MySQL, in a session that takes a backslash in a
/// string as it is.
#[derive(Debug)]
pub(in crate::fold::sql) struct Tokens;

impl Dialect for Tokens {
    fn dialect(&self) -> TypeId {
        MySqlDialect {}.dialect()
    }

    fn is_identifier_start(&self, ch: char) -> bool {
        MySqlDialect {}.is_identifier_start(ch)
    }

    fn is_identifier_part(&self, ch: char) -> bool {
        MySqlDialect {}.is_identifier_part(ch)
    }

    fn is_delimited_identifier_start(&self, ch: char) -> bool {
        MySqlDialect {}.is_delimited_identifier_start(ch)
    }

    fn supports_numeric_prefix(&self) -> bool {
        true
    }

    fn requires_single_line_comment_whitespace(&self) -> bool {
        true
    }

    fn supports_string_literal_backslash_escape(&self) -> bool {
        false
    }
}

/// A name of a column, key or anything else within a table.
pub(super) fn ident(cursor: &mut Cursor<'_>) -> Read<String> {
    match cursor.next()? {
        Token::Word(word) if matches!(word.quote_style, None | Some('`')) => Ok(word.value.clone()),
        _ => Err(Unread),
    }
}

/// The name of a table or view. One with a database may be of another than the
/// migrations', which isn't known.
pub(super) fn name(cursor: &mut Cursor<'_>) -> Read<Qualified> {
    let name = ident(cursor)?;

    if cursor.peek() == Some(&Token::Period) {
        return Err(Unread);
    }

    Ok(qualified(None, name))
}

/// `name, name`, up to something else.
pub(super) fn names(cursor: &mut Cursor<'_>) -> Read<Vec<Qualified>> {
    let mut names = vec![name(cursor)?];

    while cursor.eat_token(&Token::Comma) {
        names.push(name(cursor)?);
    }

    Ok(names)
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

/// Passes an option's `=`, if it has one, and its value, which is one word,
/// number or string.
pub(super) fn value<'a>(cursor: &mut Cursor<'a>) -> Read<&'a Token> {
    cursor.eat_token(&Token::Eq);
    cursor.next()
}

/// The string after an option's `=`, if it has one.
pub(super) fn text(cursor: &mut Cursor<'_>) -> Read<Option<String>> {
    cursor.eat_token(&Token::Eq);

    Ok(Some(cursor.string()?).filter(|text| !text.is_empty()))
}

/// Whether `token` is the word or string `word`, in any case.
pub(super) fn is(token: &Token, word: &str) -> bool {
    match token {
        Token::Word(own) => own.value.eq_ignore_ascii_case(word),
        Token::SingleQuotedString(own) | Token::DoubleQuotedString(own) => {
            own.eq_ignore_ascii_case(word)
        }
        _ => false,
    }
}
