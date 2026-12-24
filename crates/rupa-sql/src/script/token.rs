//! Grammars and the tokens they produce.

use std::ops::Range;

/// The lexical rules a script is read with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Grammar {
    /// PostgreSQL with `standard_conforming_strings` on: a backslash is
    /// literal except in `E'…'` strings. Dollar-quoted bodies are opaque.
    Postgres,
    /// MySQL, with the client's `DELIMITER` lines and executable comments
    /// (`/*! … */`). `"…"` is read as a string; under `ANSI_QUOTES` it is an
    /// identifier with the same boundaries, except for backslashes, which
    /// [`Backslash::Unknown`] covers.
    MySql(Backslash),
    /// SQLite. A `CREATE TRIGGER` with the semicolons in its body is one
    /// statement of a [`Script`](super::Script), which refuses a trigger
    /// without an end with [`SplitError::Trigger`](super::SplitError::Trigger).
    Sqlite,
}

/// How a MySQL session reads a backslash inside `'…'` and `"…"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Backslash {
    /// `NO_BACKSLASH_ESCAPES` is set: a backslash is an ordinary character.
    Literal,
    /// The session's `sql_mode` is not known. A quoted text is accepted only
    /// where both readings end it at the same byte; otherwise it is refused
    /// with [`SplitError::AmbiguousEscape`](super::SplitError::AmbiguousEscape).
    Unknown,
}

/// What a [`Token`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum TokenKind {
    /// ASCII whitespace.
    Space,
    /// A line or block comment, including MySQL optimizer hints (`/*+ … */`).
    Comment,
    /// An unquoted keyword or identifier.
    Word,
    /// A quoted identifier, quotes included (MySQL backticks, PostgreSQL
    /// `"…"`, SQLite `"…"`, `` `…` `` and `[…]`).
    QuotedIdentifier,
    /// A string literal, quotes and any `E` prefix included; also
    /// PostgreSQL dollar-quoted bodies and MySQL `"…"`.
    StringLiteral,
    /// The statement terminator in effect (`;`, or a MySQL `DELIMITER`).
    Terminator,
    /// A MySQL `DELIMITER` line, without its line break.
    Delimiter,
    /// The opening of a MySQL executable comment, version included
    /// (`/*!50003`, `/*M!100000`). MySQL runs the tokens up to the matching
    /// [`ExecutableEnd`](Self::ExecutableEnd).
    ExecutableComment,
    /// The `*/` closing a MySQL executable comment.
    ExecutableEnd,
    /// A backslash outside quotes: a client command such as `\G` or `\i`.
    ClientCommand,
    /// Anything else: punctuation, operators and numbers.
    Other,
}

/// One token of a script, borrowed from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token<'sql> {
    pub(super) kind: TokenKind,
    pub(super) text: &'sql str,
    pub(super) at: usize,
}

impl<'sql> Token<'sql> {
    /// What the token is.
    pub fn kind(&self) -> TokenKind {
        self.kind
    }

    /// The token's source text.
    pub fn text(&self) -> &'sql str {
        self.text
    }

    /// The byte offset of the token in the script.
    pub fn at(&self) -> usize {
        self.at
    }

    /// The token's byte range in the script.
    pub fn range(&self) -> Range<usize> {
        self.at..self.at + self.text.len()
    }

    /// The text between the quotes of a quoted identifier, with doubled
    /// quotes left as written; `None` for other tokens.
    pub fn unquoted(&self) -> Option<&'sql str> {
        match self.kind {
            TokenKind::QuotedIdentifier => self.text.get(1..self.text.len() - 1),
            _ => None,
        }
    }

    /// Whether the token makes a statement non-empty: anything but
    /// whitespace, comments, terminators and `DELIMITER` lines.
    pub fn is_significant(&self) -> bool {
        !matches!(
            self.kind,
            TokenKind::Space | TokenKind::Comment | TokenKind::Terminator | TokenKind::Delimiter
        )
    }
}
