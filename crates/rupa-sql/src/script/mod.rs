//! Lexical SQL scripts: per-dialect tokens and statement boundaries.
//!
//! [`Tokens`] reads a script into [`Token`]s that borrow from it, keeping
//! quoted text, quoted identifiers and comments whole. [`Script::parse`]
//! validates a whole script and [`Script::statements`] then yields each
//! statement as a slice of the input, without its terminator, skipping
//! empty and comment-only ones. Drivers split scripts with it before
//! sending anything, so a malformed script runs no statement at all, and
//! `rupa-migrate` layers its statement rules on the same tokens through
//! [`Script::parse_with`].
//!
//! What cannot be split exactly is refused with a [`SplitError`], never
//! guessed at: an unterminated quote, a MySQL string whose end depends on
//! `NO_BACKSLASH_ESCAPES` when the session's mode is unknown
//! ([`Backslash::Unknown`]), a MySQL `BEGIN … END` or flow-control body
//! that continues past a `;` (wrap it in `DELIMITER` lines), a malformed
//! `DELIMITER` line, a terminator inside a MySQL executable comment, a
//! client backslash command, PostgreSQL `BEGIN ATOMIC` bodies, and SQLite
//! `CREATE TRIGGER`, whose body holds unquoted semicolons (run a script
//! with triggers through the driver's native batch execution instead).

mod error;
mod lexer;
mod mysql;
mod postgres;
mod split;
mod sqlite;
mod token;

pub use error::SplitError;
pub use lexer::Tokens;
pub use split::{Ranges, Script, Statements};
pub use token::{Backslash, Grammar, Token, TokenKind};

#[cfg(test)]
mod tests;
