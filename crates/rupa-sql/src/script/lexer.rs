//! The token iterator and the lexical pieces the grammars share.

use super::{Grammar, SplitError, Token, TokenKind, mysql, postgres, sqlite};

/// The tokens of a script, in order. Yields an error at the first byte that
/// cannot be read, then ends.
#[derive(Debug, Clone)]
pub struct Tokens<'sql> {
    pub(super) sql: &'sql str,
    pub(super) index: usize,
    pub(super) grammar: Grammar,
    /// The MySQL statement terminator; changed by `DELIMITER` lines.
    pub(super) delimiter: &'sql str,
    /// Where the open MySQL executable comment starts.
    pub(super) executable: Option<usize>,
    /// Whether the current statement holds a significant token yet.
    pub(super) started: bool,
    done: bool,
}

impl<'sql> Tokens<'sql> {
    /// Reads `sql` with `grammar`.
    pub fn new(sql: &'sql str, grammar: Grammar) -> Self {
        Self {
            sql,
            index: 0,
            grammar,
            delimiter: ";",
            executable: None,
            started: false,
            done: false,
        }
    }

    /// The statement terminator in effect: `;` unless a MySQL `DELIMITER`
    /// line changed it.
    pub fn delimiter(&self) -> &'sql str {
        self.delimiter
    }
}

impl<'sql> Iterator for Tokens<'sql> {
    type Item = Result<Token<'sql>, SplitError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }

        if self.index >= self.sql.len() {
            self.done = true;

            return self
                .executable
                .take()
                .map(|at| Err(SplitError::Unterminated(at)));
        }

        let at = self.index;
        let read = match self.grammar {
            Grammar::Postgres => postgres::token(self.sql.as_bytes(), at),
            Grammar::MySql(backslash) => mysql::token(self, backslash),
            Grammar::Sqlite => sqlite::token(self.sql.as_bytes(), at),
        };
        let (kind, end) = match read {
            Ok(read) => read,
            Err(error) => {
                self.done = true;

                return Some(Err(error));
            }
        };
        let token = Token {
            kind,
            text: &self.sql[at..end],
            at,
        };

        self.index = end;

        if matches!(kind, TokenKind::Terminator | TokenKind::Delimiter) {
            self.started = false;
        } else {
            self.started |= token.is_significant();
        }

        Some(Ok(token))
    }
}

/// The end of the quoted text starting at `start` and closed by `end`, where
/// a doubled `end` stands for itself when `doubled`.
pub(super) fn quoted(
    bytes: &[u8],
    start: usize,
    end: u8,
    doubled: bool,
) -> Result<usize, SplitError> {
    let mut index = start + 1;

    while index < bytes.len() {
        if bytes[index] != end {
            index += 1;

            continue;
        }

        if doubled && bytes.get(index + 1) == Some(&end) {
            index += 2;

            continue;
        }

        return Ok(index + 1);
    }

    Err(SplitError::Unterminated(start))
}

/// A non-nesting `/* … */` comment.
pub(super) fn block_comment(bytes: &[u8], start: usize) -> Result<usize, SplitError> {
    let close = bytes[start + 2..]
        .windows(2)
        .position(|pair| pair == b"*/")
        .ok_or(SplitError::Unterminated(start))?;

    Ok(start + 2 + close + 2)
}

/// A comment running to the end of the line, without the line break.
pub(super) fn line_comment(bytes: &[u8], start: usize) -> usize {
    bytes[start..]
        .iter()
        .position(|byte| *byte == b'\n')
        .map_or(bytes.len(), |offset| start + offset)
}

/// A run of ASCII whitespace.
pub(super) fn spaces(bytes: &[u8], start: usize) -> usize {
    bytes[start..]
        .iter()
        .position(|byte| !byte.is_ascii_whitespace())
        .map_or(bytes.len(), |offset| start + offset)
}

/// Whether `byte` starts an unquoted identifier or keyword. Bytes of
/// multi-byte characters count, so a token never splits a character.
pub(super) fn word_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte >= 0x80
}

/// Whether `byte` continues an unquoted identifier or keyword; `$` may
/// follow the first byte in both PostgreSQL and MySQL.
pub(super) fn word_byte(byte: u8) -> bool {
    word_start(byte) || byte.is_ascii_digit() || byte == b'$'
}

/// The end of the identifier or keyword starting at `start`.
pub(super) fn word_end(bytes: &[u8], start: usize) -> usize {
    bytes[start..]
        .iter()
        .position(|byte| !word_byte(*byte))
        .map_or(bytes.len(), |offset| start + offset)
}
