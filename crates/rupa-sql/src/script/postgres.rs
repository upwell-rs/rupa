//! PostgreSQL tokens, assuming `standard_conforming_strings`.

use super::lexer::{line_comment, quoted, spaces, word_end, word_start};
use super::{SplitError, TokenKind};

/// The token starting at `start` and the byte after it.
pub(super) fn token(bytes: &[u8], start: usize) -> Result<(TokenKind, usize), SplitError> {
    let read = match bytes[start] {
        b';' => (TokenKind::Terminator, start + 1),
        byte if byte.is_ascii_whitespace() => (TokenKind::Space, spaces(bytes, start)),
        b'\'' => (TokenKind::StringLiteral, quoted(bytes, start, b'\'', true)?),
        b'"' => (
            TokenKind::QuotedIdentifier,
            quoted(bytes, start, b'"', true)?,
        ),
        b'-' if bytes.get(start + 1) == Some(&b'-') => {
            (TokenKind::Comment, line_comment(bytes, start))
        }
        b'/' if bytes.get(start + 1) == Some(&b'*') => {
            (TokenKind::Comment, nested_comment(bytes, start)?)
        }
        b'$' => match dollar_quoted(bytes, start)? {
            end if end == start + 1 => (TokenKind::Other, end),
            end => (TokenKind::StringLiteral, end),
        },
        b'\\' => (TokenKind::ClientCommand, start + 1),
        byte if word_start(byte) => {
            let end = word_end(bytes, start);

            if matches!(&bytes[start..end], b"E" | b"e") && bytes.get(end) == Some(&b'\'') {
                (TokenKind::StringLiteral, escaped(bytes, start, end)?)
            } else {
                (TokenKind::Word, end)
            }
        }
        _ => (TokenKind::Other, start + 1),
    };

    Ok(read)
}

/// An `E'...'` string, where a backslash escapes the next byte.
fn escaped(bytes: &[u8], start: usize, quote: usize) -> Result<usize, SplitError> {
    let mut index = quote + 1;

    while index < bytes.len() {
        index = match bytes[index] {
            b'\\' => index + 2,
            b'\'' if bytes.get(index + 1) == Some(&b'\'') => index + 2,
            b'\'' => return Ok(index + 1),
            _ => index + 1,
        };
    }

    Err(SplitError::Unterminated(start))
}

fn nested_comment(bytes: &[u8], start: usize) -> Result<usize, SplitError> {
    let mut depth = 0usize;
    let mut index = start;

    while index + 1 < bytes.len() {
        match &bytes[index..index + 2] {
            b"/*" => {
                depth += 1;
                index += 2;
            }
            b"*/" => {
                depth -= 1;
                index += 2;

                if depth == 0 {
                    return Ok(index);
                }
            }
            _ => index += 1,
        }
    }

    Err(SplitError::Unterminated(start))
}

/// A `$tag$...$tag$` body, or a lone `$` such as a `$1` parameter. A `$`
/// inside a word never reaches this, since words may contain `$`.
fn dollar_quoted(bytes: &[u8], start: usize) -> Result<usize, SplitError> {
    let tag_end = match bytes.get(start + 1) {
        Some(b'$') => start + 1,
        Some(byte) if word_start(*byte) => {
            let end = bytes[start + 1..]
                .iter()
                .position(|byte| !(word_start(*byte) || byte.is_ascii_digit()))
                .map_or(bytes.len(), |offset| start + 1 + offset);

            if bytes.get(end) != Some(&b'$') {
                return Ok(start + 1);
            }

            end
        }
        _ => return Ok(start + 1),
    };
    let tag = &bytes[start..=tag_end];
    let body = tag_end + 1;

    bytes[body..]
        .windows(tag.len())
        .position(|window| window == tag)
        .map(|offset| body + offset + tag.len())
        .ok_or(SplitError::Unterminated(start))
}
