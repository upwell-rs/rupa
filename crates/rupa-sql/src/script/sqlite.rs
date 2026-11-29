//! SQLite tokens.

use super::lexer::{block_comment, line_comment, quoted, spaces, word_end, word_start};
use super::{SplitError, TokenKind};

/// The token starting at `start` and the byte after it.
pub(super) fn token(bytes: &[u8], start: usize) -> Result<(TokenKind, usize), SplitError> {
    let read = match bytes[start] {
        b';' => (TokenKind::Terminator, start + 1),
        byte if byte.is_ascii_whitespace() => (TokenKind::Space, spaces(bytes, start)),
        b'\'' => (TokenKind::StringLiteral, quoted(bytes, start, b'\'', true)?),
        quote @ (b'"' | b'`') => (
            TokenKind::QuotedIdentifier,
            quoted(bytes, start, quote, true)?,
        ),
        b'[' => (
            TokenKind::QuotedIdentifier,
            quoted(bytes, start, b']', false)?,
        ),
        b'-' if bytes.get(start + 1) == Some(&b'-') => {
            (TokenKind::Comment, line_comment(bytes, start))
        }
        b'/' if bytes.get(start + 1) == Some(&b'*') => {
            (TokenKind::Comment, block_comment(bytes, start)?)
        }
        byte if word_start(byte) => (TokenKind::Word, word_end(bytes, start)),
        _ => (TokenKind::Other, start + 1),
    };

    Ok(read)
}
