//! SQL as errors show it: without what may be a secret, which literals and
//! comments can hold, and on MySQL and SQLite some bare words too.
//!
//! A quote too many or too few turns literals and the text between them
//! around. So nothing is shown of a script in which it isn't
//! [certain](is_certain) what is quoted. Of any other a statement is shown up
//! to its first literal, but only if it is one of those [`Reach`] knows.

use std::ops::Range;

use rupa_sql::script::{Grammar, Token, TokenKind, Tokens};

use super::quotes::is_certain;
use super::reach::Reach;

/// What stands for what isn't shown.
const MASK: &str = "***";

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

/// The words after `DEFAULT` that SQLite doesn't take for a string. `VALUES`
/// is of an `INSERT`.
const DEFAULTS: [&str; 7] = [
    "CURRENT_DATE",
    "CURRENT_TIME",
    "CURRENT_TIMESTAMP",
    "FALSE",
    "NULL",
    "TRUE",
    "VALUES",
];

/// How much of a token is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    Whole,
    /// Only the quotes around it.
    Quotes,
    /// Neither it nor what comes after it.
    Nothing,
}

/// The bytes `shown` of the script `sql` in `grammar`, without comments and up
/// to the first text that may be a literal. The script is read from its
/// start, so that a line within a literal or a statement is known as one.
pub(super) fn masked(grammar: Grammar, sql: &str, shown: Range<usize>) -> String {
    let mut text = String::new();
    let mut reach = Reach::new(grammar);
    let mut before = None;
    let tokens = Tokens::new(sql, grammar)
        .map_while(Result::ok)
        .take_while(|token| token.range().start < shown.end);

    if !is_certain(grammar, sql) {
        return MASK.to_owned();
    }

    for token in tokens {
        let range = token.range();
        let part = part(grammar, sql, before, token);
        let reached = reach.takes(token);

        if token.is_significant() {
            before = Some(token);
        } else if token.kind() == TokenKind::Terminator {
            before = None;
        }

        if range.end <= shown.start {
            continue;
        }

        if token.kind() == TokenKind::Comment {
            if token.text().starts_with(['-', '#']) {
                text.truncate(text.trim_end_matches([' ', '\t']).len());
            } else if !text.ends_with(char::is_whitespace) {
                text.push(' ');
            }

            continue;
        }

        match part {
            Shown::Whole if reached => {
                text.push_str(&sql[range.start.max(shown.start)..range.end.min(shown.end)]);
            }
            Shown::Quotes if reached => {
                let quoted = token.text();

                text.extend([&quoted[..1], MASK, &quoted[quoted.len() - 1..]]);
            }
            _ => {
                text.push_str(MASK);

                break;
            }
        }
    }

    text.trim().to_owned()
}

/// How much of `token` of the script `sql` is shown, which comes after
/// `before` in its statement.
fn part(grammar: Grammar, sql: &str, before: Option<Token<'_>>, token: Token<'_>) -> Shown {
    let hidden = match token.kind() {
        TokenKind::StringLiteral | TokenKind::ExecutableComment | TokenKind::Delimiter => true,
        TokenKind::Other if grammar != Grammar::Postgres => {
            let rest = &sql.as_bytes()[token.at()..];

            matches!(
                rest,
                [b'0', b'x' | b'X' | b'b' | b'B', ..] | [b'-', b'-', ..]
            )
        }
        TokenKind::QuotedIdentifier | TokenKind::Word if grammar == Grammar::Sqlite => {
            is_string(before, token)
        }
        _ => false,
    };

    if hidden {
        Shown::Nothing
    } else if token.kind() == TokenKind::QuotedIdentifier && may_hide(grammar, token) {
        Shown::Quotes
    } else {
        Shown::Whole
    }
}

/// Whether SQLite may take the name `token` after `before` for a string: one
/// in double quotes where that can stand and nothing has the name, and any
/// that is a default.
fn is_string(before: Option<Token<'_>>, token: Token<'_>) -> bool {
    let is_any = |token: Token<'_>, words: &[&str]| {
        token.kind() == TokenKind::Word
            && words
                .iter()
                .any(|word| token.text().eq_ignore_ascii_case(word))
    };
    let named = before.is_some_and(|before| before.text() == "." || is_any(before, &BEFORE_NAMES));

    if before.is_some_and(|before| is_any(before, &["DEFAULT"])) {
        !is_any(token, &DEFAULTS)
    } else {
        token.text().starts_with('"') && !named
    }
}

/// Whether the quoted name `token` may be the text between two literals. The
/// quotes of MySQL and SQLite for names close at the next one of their own,
/// whatever is between them, so there only what looks like a name is one.
fn may_hide(grammar: Grammar, token: Token<'_>) -> bool {
    if grammar == Grammar::Postgres {
        return token.text().contains(['\'', '$']);
    }

    token.unquoted().is_none_or(|name| {
        !name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
    })
}
