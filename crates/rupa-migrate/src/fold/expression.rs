//! The text of an expression a script writes: the columns it names, and the
//! text once one of them is renamed.

use rupa_sql::script::{Grammar, Token, TokenKind, Tokens};

use super::spell;

/// Which words before a name make it something other than a column: a type, a
/// collation, or the rest of `AT TIME ZONE`.
const NOT_COLUMNS: [&str; 4] = ["as", "collate", "at", "time"];

/// Which of them can't be a column's name without quotes.
const RESERVED: [&str; 2] = ["as", "collate"];

/// Every name in the PostgreSQL expression `text` that may be a column's, in
/// order. A keyword is one too, so the caller compares them with columns.
pub(super) fn columns(text: &str) -> Vec<String> {
    let tokens = significant(text);

    (0..tokens.len())
        .filter(|&at| is_column(&tokens, at))
        .filter_map(|at| name(&tokens[at]))
        .collect()
}

/// Whether the PostgreSQL expression `text` names something other than a
/// column `name`: a function, a type, a schema, or in a string a sequence.
#[cfg(feature = "schema")]
pub(super) fn mentions(text: &str, name: &str) -> bool {
    let tokens = significant(text);

    tokens.iter().enumerate().any(|(at, token)| {
        if token.kind() == TokenKind::StringLiteral {
            return token
                .text()
                .split(['\'', '"', '.'])
                .any(|part| part.trim().eq_ignore_ascii_case(name));
        }

        !is_column(&tokens, at) && self::name(token).is_some_and(|own| own == name)
    })
}

/// `text` with the column `from` renamed to `to`.
pub(super) fn renamed(text: &str, from: &str, to: &str) -> String {
    let tokens = significant(text);
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;

    for (at, token) in tokens.iter().enumerate() {
        if is_column(&tokens, at) && name(token).is_some_and(|name| name == from) {
            out.push_str(&text[copied..token.at()]);
            out.push_str(&spell::postgres_ident(to));
            copied = token.range().end;
        }
    }

    out.push_str(&text[copied..]);

    out
}

/// The tokens of `text` without spaces and comments, up to one that can't be
/// read.
fn significant(text: &str) -> Vec<Token<'_>> {
    Tokens::new(text, Grammar::Postgres)
        .map_while(Result::ok)
        .filter(Token::is_significant)
        .collect()
}

/// Whether the name at `at` can be a column's: neither a function's, a
/// table's or schema's before a dot, a type's after a cast or before a
/// string, nor the subject of `EXTRACT`.
fn is_column(tokens: &[Token<'_>], at: usize) -> bool {
    let text = |at: Option<usize>| at.and_then(|at| tokens.get(at)).map_or("", Token::text);
    let mut start = at;

    while text(start.checked_sub(1)) == "." && start > 1 {
        start -= 2;
    }

    let before = |count| text(start.checked_sub(count));
    let cast = before(1) == ":" && before(2) == ":";
    let other = NOT_COLUMNS
        .iter()
        .any(|own| before(1).eq_ignore_ascii_case(own));
    let reserved = RESERVED
        .iter()
        .any(|own| text(Some(at)).eq_ignore_ascii_case(own));
    let typed = tokens
        .get(at + 1)
        .is_some_and(|next| next.kind() == TokenKind::StringLiteral);
    let subject = before(1) == "(" && before(2).eq_ignore_ascii_case("extract");

    !matches!(text(Some(at + 1)), "(" | ".") && !cast && !typed && !other && !reserved && !subject
}

/// The name a word or quoted identifier stands for.
fn name(token: &Token<'_>) -> Option<String> {
    match token.kind() {
        TokenKind::Word => Some(token.text().to_ascii_lowercase()),
        TokenKind::QuotedIdentifier => Some(token.unquoted()?.replace("\"\"", "\"")),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
