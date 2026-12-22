//! SQL as errors show it: without what may be a secret, which literals and
//! comments can hold.
//!
//! A quote too many or too few turns literals and the text between them
//! around. Text that isn't certain to lie outside a literal isn't shown: a
//! script that can't be read to its end shows nothing, and neither does what
//! touches a quote where SQL has a space or punctuation.

use std::ops::Range;

use rupa_sql::script::{Grammar, Token, TokenKind, Tokens};

/// What stands for what isn't shown.
const MASK: &str = "***";

/// The words a literal may follow without a space, as in `N'..'`.
const PREFIXES: [&str; 3] = ["b", "n", "x"];

/// What becomes of quoted text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Quoted {
    /// Each literal is masked and the text around it is shown.
    Masked,
    /// Nothing from the first quote on is shown, since in text that can't be
    /// split into words it isn't certain where a literal ends.
    Cut,
}

/// The bytes `shown` of the PostgreSQL script `sql` without comments, and with
/// its literals as `quoted` says. The script is read from its start, so that a
/// line within a literal is known as one.
pub(super) fn masked(sql: &str, shown: Range<usize>, quoted: Quoted) -> String {
    let mut text = String::new();
    let mut previous: Option<Token<'_>> = None;

    if !is_whole(sql) {
        return MASK.to_owned();
    }

    for token in Tokens::new(sql, Grammar::Postgres).map_while(Result::ok) {
        let range = token.range();
        let before = previous.replace(token);

        if range.start >= shown.end {
            break;
        }

        if before.is_some_and(|before| runs_on(before, token)) {
            text.push_str(MASK);

            break;
        }

        if range.end <= shown.start {
            continue;
        }

        if before.is_some_and(|before| runs_into(before, token)) {
            text.truncate(text.trim_end_matches(|c: char| !c.is_whitespace()).len());
            text.push_str(MASK);

            break;
        }

        match (token.kind(), quoted) {
            (TokenKind::StringLiteral | TokenKind::QuotedIdentifier, Quoted::Cut) => {
                text.push_str(MASK);

                break;
            }
            (TokenKind::StringLiteral, Quoted::Masked) => {
                text.push('\'');
                text.push_str(MASK);
                text.push('\'');
            }
            (TokenKind::QuotedIdentifier, Quoted::Masked) if token.text().contains(['\'', '$']) => {
                text.push('"');
                text.push_str(MASK);
                text.push('"');
            }
            (TokenKind::Comment, _) if token.text().starts_with("--") => {
                text.truncate(text.trim_end_matches([' ', '\t']).len());
            }
            (TokenKind::Comment, _) => {
                if !text.ends_with(char::is_whitespace) {
                    text.push(' ');
                }
            }
            _ => text.push_str(&sql[range.start.max(shown.start)..range.end.min(shown.end)]),
        }
    }

    text.trim().to_owned()
}

/// Whether `sql` can be read to its end. If not, a quote may be missing
/// anywhere before that. A word that ends in a `$` or has two in a row most
/// likely holds such a quote.
fn is_whole(sql: &str) -> bool {
    Tokens::new(sql, Grammar::Postgres).all(|token| {
        token.is_ok_and(|token| match token.kind() {
            TokenKind::ClientCommand => false,
            TokenKind::Word => !token.text().ends_with('$') && !token.text().contains("$$"),
            _ => true,
        })
    })
}

/// Whether `token` goes on right where the quoted text `before` ended, as the
/// rest of a literal with a quote in it does. `LANGUAGE` may follow the body
/// of a function.
fn runs_on(before: Token<'_>, token: Token<'_>) -> bool {
    is_quoted(before)
        && (is_quoted(token) || is_word(token))
        && !token.text().eq_ignore_ascii_case("language")
}

/// Whether the quoted text `token` starts right where the word `before` ended,
/// as the closing quote of a literal without an opening one does.
fn runs_into(before: Token<'_>, token: Token<'_>) -> bool {
    let prefix = PREFIXES
        .iter()
        .any(|prefix| before.text().eq_ignore_ascii_case(prefix));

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
