//! What a PostgreSQL expression names besides columns: relations, functions,
//! types and schemas.

use rupa_sql::script::{Grammar, Token, TokenKind};

use crate::fold::expression::{self, is_any, is_column, name, significant};

/// Which strings of an expression name something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::fold::sql) enum Strings {
    /// Any may, as that of `nextval` names a sequence.
    All,
    /// Only one that is cast to `regclass`.
    Relations,
}

/// Whether the PostgreSQL expression `text` names something other than a
/// column `name`: a function, a type, a schema, or in one of `strings` a
/// relation.
pub(in crate::fold::sql) fn mentions(text: &str, name: &str, strings: Strings) -> bool {
    let tokens = significant(text, Grammar::Postgres);
    let cast = |at: usize| {
        let after = tokens.get(at + 1..at + 4).unwrap_or_default();

        after
            .iter()
            .map(Token::text)
            .zip([":", ":", "regclass"])
            .filter(|(own, wanted)| own.eq_ignore_ascii_case(wanted))
            .count()
            == 3
    };

    tokens.iter().enumerate().any(|(at, token)| {
        if token.kind() == TokenKind::StringLiteral {
            return (strings == Strings::All || cast(at))
                && parts(token.text()).any(|part| part.eq_ignore_ascii_case(name));
        }

        !is_column(&tokens, at) && expression::name(token).is_some_and(|own| own == name)
    })
}

/// The parts of the name a string may hold, as in `'app."Users"'`.
pub(in crate::fold::sql) fn parts(text: &str) -> impl Iterator<Item = &str> {
    text.split(['\'', '"', '.']).map(str::trim)
}

/// The names in the PostgreSQL expression `text` that parentheses follow,
/// apart from those of types.
pub(in crate::fold::sql) fn calls(text: &str) -> Vec<String> {
    let tokens = significant(text, Grammar::Postgres);
    let text = |at: Option<usize>| at.and_then(|at| tokens.get(at)).map_or("", Token::text);

    (0..tokens.len())
        .filter(|&at| text(Some(at + 1)) == "(")
        .filter(|&at| !is_any(text(at.checked_sub(1)), &[":", "as"]))
        .filter_map(|at| name(&tokens[at]))
        .collect()
}

#[cfg(test)]
mod tests;
