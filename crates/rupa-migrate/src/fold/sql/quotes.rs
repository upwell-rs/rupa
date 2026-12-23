//! Whether it is certain which parts of a script are quoted, and so may be
//! shown in an error.

use rupa_sql::script::{Grammar, Token, TokenKind, Tokens};

/// The words a literal may follow without a space, as in `N'..'`.
const PREFIXES: [&str; 3] = ["b", "n", "x"];

/// The character sets MySQL takes before a literal. One that is missing here
/// only hides more.
const INTRODUCERS: [&str; 10] = [
    "_ascii", "_binary", "_latin1", "_ucs2", "_utf16", "_utf16le", "_utf32", "_utf8", "_utf8mb3",
    "_utf8mb4",
];

/// Whether it is certain which parts of `sql` are literals: it can be read to
/// its end, and nowhere in it a quote touches what SQL has a space or
/// punctuation before. A word that ends in a `$` or has two in a row most
/// likely holds a quote, as does a `$` alone where that is none.
pub(super) fn is_certain(grammar: Grammar, sql: &str) -> bool {
    let mut previous: Option<Token<'_>> = None;

    Tokens::new(sql, grammar).all(|token| {
        token.is_ok_and(|token| {
            let readable = match token.kind() {
                TokenKind::ClientCommand => false,
                TokenKind::Word => !token.text().ends_with('$') && !token.text().contains("$$"),
                TokenKind::Other => grammar == Grammar::Postgres || !token.text().contains('$'),
                _ => true,
            };
            let touches = previous
                .replace(token)
                .is_some_and(|before| runs_on(before, token) || runs_into(grammar, before, token));

            readable && !touches
        })
    })
}

/// Whether `token` goes on right where the quoted text `before` ended, as the
/// rest of a literal with a quote in it does. `LANGUAGE` may follow the body
/// of a function in dollar quotes.
fn runs_on(before: Token<'_>, token: Token<'_>) -> bool {
    let language = before.text().starts_with('$') && token.text().eq_ignore_ascii_case("language");

    is_quoted(before) && (is_quoted(token) || is_word(token)) && !language
}

/// Whether the quoted text `token` starts right where the word `before` ended,
/// as the closing quote of a literal without an opening one does.
fn runs_into(grammar: Grammar, before: Token<'_>, token: Token<'_>) -> bool {
    let is_any = |words: &[&str]| {
        words
            .iter()
            .any(|word| before.text().eq_ignore_ascii_case(word))
    };
    let prefix = match grammar {
        Grammar::Sqlite => token.text().starts_with('\'') && is_any(&["x"]),
        Grammar::MySql(_) => {
            token.kind() == TokenKind::StringLiteral && (is_any(&PREFIXES) || is_any(&INTRODUCERS))
        }
        _ => is_any(&PREFIXES),
    };

    is_quoted(token) && is_word(before) && !prefix
}

fn is_quoted(token: Token<'_>) -> bool {
    matches!(
        token.kind(),
        TokenKind::StringLiteral | TokenKind::QuotedIdentifier
    )
}

/// Whether `token` is a word or a digit of a number.
fn is_word(token: Token<'_>) -> bool {
    token.kind() == TokenKind::Word
        || (token.kind() == TokenKind::Other
            && token.text().starts_with(|c: char| c.is_ascii_digit()))
}
