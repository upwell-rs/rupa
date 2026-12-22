//! SQL as errors show it: without what may be a secret, which literals and
//! comments can hold.

use std::ops::Range;

use rupa_sql::script::{Grammar, TokenKind, Tokens};

/// What stands for what isn't shown.
const MASK: &str = "***";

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

    for token in Tokens::new(sql, Grammar::Postgres) {
        let token = match token {
            Ok(token) => token,
            Err(error) => {
                if error.at() < shown.end {
                    text.push_str(MASK);
                }

                break;
            }
        };
        let range = token.range();

        if range.start >= shown.end {
            break;
        }

        if range.end <= shown.start {
            continue;
        }

        match (token.kind(), quoted) {
            (TokenKind::StringLiteral | TokenKind::QuotedIdentifier, Quoted::Cut)
            | (TokenKind::ClientCommand, _) => {
                text.push_str(MASK);

                break;
            }
            (TokenKind::StringLiteral, Quoted::Masked) => {
                text.push('\'');
                text.push_str(MASK);
                text.push('\'');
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
