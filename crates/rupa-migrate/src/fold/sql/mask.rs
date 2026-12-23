//! SQL as errors show it: without what may be a secret, which literals and
//! comments can hold.
//!
//! A quote too many or too few turns literals and the text between them
//! around. So nothing is shown of a script that can't be read to its end, or
//! in which a quote touches something where SQL has a space or punctuation.
//! Of any other a statement is shown up to its first literal.

use std::ops::Range;

use rupa_sql::script::{Grammar, Token, TokenKind, Tokens};

/// What stands for what isn't shown.
const MASK: &str = "***";

/// The words a literal may follow without a space, as in `N'..'`.
const PREFIXES: [&str; 3] = ["b", "n", "x"];

/// The words of SQLite that only a name can follow.
const BEFORE_NAMES: [&str; 13] = [
    "ADD",
    "COLUMN",
    "DROP",
    "EXISTS",
    "INDEX",
    "INTO",
    "REFERENCES",
    "RENAME",
    "TABLE",
    "TO",
    "TRIGGER",
    "UPDATE",
    "VIEW",
];

/// The bytes `shown` of the script `sql` in `grammar`, without comments and up
/// to their first literal, which on SQLite may be in double quotes. The script is read from its start, so that a line
/// within a literal is known as one.
pub(super) fn masked(grammar: Grammar, sql: &str, shown: Range<usize>) -> String {
    let mut text = String::new();
    let tokens = Tokens::new(sql, grammar)
        .map_while(Result::ok)
        .skip_while(|token| token.range().end <= shown.start)
        .take_while(|token| token.range().start < shown.end);

    if !is_certain(grammar, sql) {
        return MASK.to_owned();
    }

    let mut named = false;

    for token in tokens {
        let range = token.range();
        let is_name = grammar != Grammar::Sqlite || named;

        if token.is_significant() {
            named = names_next(token);
        }

        match token.kind() {
            TokenKind::StringLiteral | TokenKind::ExecutableComment => {
                text.push_str(MASK);

                break;
            }
            TokenKind::QuotedIdentifier if !is_name && token.text().starts_with('"') => {
                text.push_str(MASK);

                break;
            }
            TokenKind::QuotedIdentifier if may_hide(token) => {
                let quote = &token.text()[..1];

                text.extend([quote, MASK, quote]);
            }
            TokenKind::Comment if token.text().starts_with(['-', '#']) => {
                text.truncate(text.trim_end_matches([' ', '\t']).len());
            }
            TokenKind::Comment => {
                if !text.ends_with(char::is_whitespace) {
                    text.push(' ');
                }
            }
            _ => text.push_str(&sql[range.start.max(shown.start)..range.end.min(shown.end)]),
        }
    }

    text.trim().to_owned()
}

/// Whether it is certain which parts of `sql` are literals: it can be read to
/// its end, and nowhere in it a quote touches what SQL has a space or
/// punctuation before. A word that ends in a `$` or has two in a row most
/// likely holds a quote.
fn is_certain(grammar: Grammar, sql: &str) -> bool {
    let mut previous: Option<Token<'_>> = None;

    Tokens::new(sql, grammar).all(|token| {
        token.is_ok_and(|token| {
            let readable = match token.kind() {
                TokenKind::ClientCommand => false,
                TokenKind::Word if grammar == Grammar::Postgres => {
                    !token.text().ends_with('$') && !token.text().contains("$$")
                }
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
/// as the closing quote of a literal without an opening one does. On MySQL the
/// word may be the character set of a literal.
fn runs_into(grammar: Grammar, before: Token<'_>, token: Token<'_>) -> bool {
    let word = before.text();
    let prefix = PREFIXES
        .iter()
        .any(|prefix| word.eq_ignore_ascii_case(prefix))
        || (grammar != Grammar::Postgres
            && word.starts_with('_')
            && token.kind() == TokenKind::StringLiteral);

    is_quoted(token) && is_word(before) && !prefix
}

/// Whether what comes after `token` can only be a name: SQLite takes text in
/// double quotes for a string where that can stand and nothing has the name.
fn names_next(token: Token<'_>) -> bool {
    token.text() == "."
        || (token.kind() == TokenKind::Word
            && BEFORE_NAMES
                .iter()
                .any(|word| token.text().eq_ignore_ascii_case(word)))
}

/// Whether the quoted name `token` may be the text between two literals.
fn may_hide(token: Token<'_>) -> bool {
    let text = token.text();

    text.contains(['\'', '$']) || (text.starts_with('`') && text.contains('"'))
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
