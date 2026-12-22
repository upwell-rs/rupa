//! The text of an expression a script writes: the columns it names, and the
//! text once one of them is renamed.

use rupa_sql::script::{Grammar, Token, TokenKind, Tokens};

use super::{keywords, names, spell};

/// Which words before a name make it something other than a column: a type, a
/// collation, or what follows `IS`.
const BEFORE_OTHERS: [&str; 3] = ["as", "collate", "is"];

/// Words next to each other that together are syntax, so that neither is a
/// column.
const PHRASES: [(&str, &str); 14] = [
    ("at", "time"),
    ("at", "local"),
    ("time", "zone"),
    ("time", "with"),
    ("time", "without"),
    ("timestamp", "with"),
    ("timestamp", "without"),
    ("without", "time"),
    ("double", "precision"),
    ("character", "varying"),
    ("char", "varying"),
    ("bit", "varying"),
    ("national", "character"),
    ("national", "char"),
];

/// The fields an `interval` can be limited to.
const INTERVAL_FIELDS: [&str; 6] = ["year", "month", "day", "hour", "minute", "second"];

/// Every name in the PostgreSQL expression `text` that may be a column's, in
/// order. Some keywords are among them, so the caller compares them with
/// columns.
pub(super) fn columns(text: &str) -> Vec<String> {
    let tokens = significant(text);

    (0..tokens.len())
        .filter(|&at| is_column(&tokens, at))
        .filter_map(|at| name(&tokens[at]))
        .collect()
}

/// Which strings of an expression name something.
#[cfg(feature = "schema")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Strings {
    /// Any may, as that of `nextval` names a sequence.
    All,
    /// Only one that is cast to `regclass`.
    Relations,
}

/// Whether the PostgreSQL expression `text` names something other than a
/// column `name`: a function, a type, a schema, or in one of `strings` a
/// relation.
#[cfg(feature = "schema")]
pub(super) fn mentions(text: &str, name: &str, strings: Strings) -> bool {
    let tokens = significant(text);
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
                && token
                    .text()
                    .split(['\'', '"', '.'])
                    .any(|part| part.trim().eq_ignore_ascii_case(name));
        }

        !is_column(&tokens, at) && self::name(token).is_some_and(|own| own == name)
    })
}

/// The names in the PostgreSQL expression `text` that parentheses follow,
/// apart from those of types.
#[cfg(feature = "schema")]
pub(super) fn calls(text: &str) -> Vec<String> {
    let tokens = significant(text);
    let text = |at: Option<usize>| at.and_then(|at| tokens.get(at)).map_or("", Token::text);

    (0..tokens.len())
        .filter(|&at| text(Some(at + 1)) == "(")
        .filter(|&at| !is_any(text(at.checked_sub(1)), &[":", "as"]))
        .filter_map(|at| name(&tokens[at]))
        .collect()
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
/// table's or schema's before a dot, a field's after a value, an argument's, a
/// type's, a keyword, nor the subject of `EXTRACT`.
fn is_column(tokens: &[Token<'_>], at: usize) -> bool {
    let token = |at: Option<usize>| at.and_then(|at| tokens.get(at));
    let text = |at| token(at).map_or("", Token::text);
    let literal = |at| token(at).is_some_and(|own| own.kind() == TokenKind::StringLiteral);
    let mut start = at;

    while text(start.checked_sub(1)) == "." && start > 1 {
        start -= 2;
    }

    let own = text(Some(at));
    let before = |count| text(start.checked_sub(count));
    let after = |count| text(Some(at + count));
    let argument = matches!((after(1), after(2)), ("=", ">") | (":", "="));
    let field = !matches!(
        token(Some(start)).map(Token::kind),
        Some(TokenKind::Word | TokenKind::QuotedIdentifier)
    );
    let typed = (before(1), before(2)) == (":", ":")
        || literal(Some(at + 1))
        || literal(start.checked_sub(1))
        || is_any(before(1), &BEFORE_OTHERS)
        || (is_any(before(1), &["not"]) && is_any(before(2), &["is"]));
    let limit = is_any(own, &INTERVAL_FIELDS)
        && (is_any(before(1), &["interval"])
            || (is_any(before(1), &["to"]) && is_any(before(2), &INTERVAL_FIELDS)));
    let keyword = is_phrase(before(1), own)
        || is_phrase(own, after(1))
        || (start == at && !keywords::can_be_column(own));
    let subject = before(1) == "(" && is_any(before(2), &["extract"]);

    !matches!(after(1), "(" | ".") && !(argument || field || typed || limit || keyword || subject)
}

fn is_any(word: &str, words: &[&str]) -> bool {
    words.iter().any(|own| own.eq_ignore_ascii_case(word))
}

fn is_phrase(first: &str, second: &str) -> bool {
    PHRASES
        .iter()
        .any(|(one, two)| one.eq_ignore_ascii_case(first) && two.eq_ignore_ascii_case(second))
}

/// The name a word or quoted identifier stands for.
fn name(token: &Token<'_>) -> Option<String> {
    let mut name = match token.kind() {
        TokenKind::Word => token.text().to_ascii_lowercase(),
        TokenKind::QuotedIdentifier => token.unquoted()?.replace("\"\"", "\""),
        _ => return None,
    };

    name.truncate(names::postgres_cut(&name).len());

    Some(name)
}

#[cfg(test)]
mod tests;
