//! MySQL tokens, with the client's `DELIMITER` lines and executable comments.

use super::lexer::{block_comment, line_comment, quoted, spaces, word_byte, word_start};
use super::{Backslash, SplitError, TokenKind, Tokens};

/// Bytes a `DELIMITER` argument may not contain: quotes and backslashes
/// would change how the rest of the script is read.
const UNSAFE_DELIMITER_BYTES: &[u8] = b"'\"`\\";

/// The token at the cursor of `tokens` and the byte after it; updates the
/// delimiter and the open executable comment.
pub(super) fn token(
    tokens: &mut Tokens<'_>,
    backslash: Backslash,
) -> Result<(TokenKind, usize), SplitError> {
    let bytes = tokens.sql.as_bytes();
    let start = tokens.index;
    let delimiter = tokens.delimiter.as_bytes();

    if bytes[start..].starts_with(delimiter) {
        if tokens.executable.is_some() {
            return Err(SplitError::Executable(start));
        }

        return Ok((TokenKind::Terminator, start + delimiter.len()));
    }

    if !tokens.started && tokens.executable.is_none() && delimiter_line(bytes, start) {
        let (end, delimiter) = delimiter_argument(tokens.sql, start)?;

        tokens.delimiter = delimiter;

        return Ok((TokenKind::Delimiter, end));
    }

    let read = match bytes[start] {
        byte if byte.is_ascii_whitespace() => (TokenKind::Space, spaces(bytes, start)),
        quote @ (b'\'' | b'"') => (
            TokenKind::StringLiteral,
            string(bytes, start, quote, backslash)?,
        ),
        b'`' => (
            TokenKind::QuotedIdentifier,
            quoted(bytes, start, b'`', true)?,
        ),
        _ if line_comment_start(bytes, start) => (TokenKind::Comment, line_comment(bytes, start)),
        b'/' if bytes[start..].starts_with(b"/*") => {
            if tokens.executable.is_some() {
                return Err(SplitError::Executable(start));
            }

            match executable_version(bytes, start) {
                Some(end) => {
                    tokens.executable = Some(start);

                    (TokenKind::ExecutableComment, end)
                }
                None => (TokenKind::Comment, block_comment(bytes, start)?),
            }
        }
        b'*' if tokens.executable.is_some() && bytes[start..].starts_with(b"*/") => {
            tokens.executable = None;

            (TokenKind::ExecutableEnd, start + 2)
        }
        b'\\' => (TokenKind::ClientCommand, start + 1),
        byte if word_start(byte) => (TokenKind::Word, word_end(bytes, start, delimiter)),
        byte if byte.is_ascii_digit() => (TokenKind::Other, word_end(bytes, start, delimiter)),
        _ => (TokenKind::Other, start + 1),
    };

    Ok(read)
}

/// The end of a word starting at `start`; a delimiter other than `;` ends it
/// too, as the client sees `END$$` as `END` then `$$`. MySQL identifiers may
/// start with digits, so a digit run is read the same way.
fn word_end(bytes: &[u8], start: usize, delimiter: &[u8]) -> usize {
    let mut index = start + 1;

    while index < bytes.len() && word_byte(bytes[index]) && !bytes[index..].starts_with(delimiter) {
        index += 1;
    }

    index
}

/// `#` always starts a line comment; `--` only when whitespace, a control
/// character or the end of input follows, otherwise it is two minus signs.
fn line_comment_start(bytes: &[u8], index: usize) -> bool {
    match &bytes[index..] {
        [b'#', ..] | [b'-', b'-'] => true,
        [b'-', b'-', next, ..] => next.is_ascii_whitespace() || next.is_ascii_control(),
        _ => false,
    }
}

/// The end of the `/*!` or `/*M!` opener and its version digits at `start`,
/// if it opens an executable comment.
fn executable_version(bytes: &[u8], start: usize) -> Option<usize> {
    let rest = &bytes[start + 2..];
    let bang = match rest {
        [b'!', ..] => 1,
        [b'M', b'!', ..] => 2,
        _ => return None,
    };
    let digits = rest[bang..]
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();

    Some(start + 2 + bang + digits)
}

/// A `'…'` or `"…"` string. Doubled quotes always stand for themselves; a
/// backslash escapes the next byte only without `NO_BACKSLASH_ESCAPES`.
///
/// With [`Backslash::Unknown`] the string is scanned as if backslashes were
/// literal. The two readings disagree exactly where an odd run of
/// backslashes comes right before a quote, so that is refused.
fn string(
    bytes: &[u8],
    start: usize,
    quote: u8,
    backslash: Backslash,
) -> Result<usize, SplitError> {
    let mut index = start + 1;

    while index < bytes.len() {
        if bytes[index] != quote {
            index += 1;

            continue;
        }

        if backslash == Backslash::Unknown {
            let run = bytes[start + 1..index]
                .iter()
                .rev()
                .take_while(|byte| **byte == b'\\')
                .count();

            if run % 2 == 1 {
                return Err(SplitError::AmbiguousEscape(start));
            }
        }

        if bytes.get(index + 1) == Some(&quote) {
            index += 2;

            continue;
        }

        return Ok(index + 1);
    }

    Err(SplitError::Unterminated(start))
}

/// Whether a `DELIMITER` command starts at `start`: the word, in any case,
/// then a space or tab. A newline or the end of input right after it is a
/// malformed line, which [`delimiter_argument`] refuses.
fn delimiter_line(bytes: &[u8], start: usize) -> bool {
    const WORD: &[u8] = b"delimiter";

    let Some(word) = bytes.get(start..start + WORD.len()) else {
        return false;
    };

    word.eq_ignore_ascii_case(WORD)
        && bytes
            .get(start + WORD.len())
            .is_none_or(|next| !word_byte(*next))
}

/// The end of the `DELIMITER` line at `start`, without its line break, and
/// its one argument.
fn delimiter_argument(sql: &str, start: usize) -> Result<(usize, &str), SplitError> {
    let bytes = sql.as_bytes();
    let end = line_comment(bytes, start);
    let mut words = sql[start + "delimiter".len()..end].split_ascii_whitespace();
    let refused = SplitError::Delimiter(start);
    let (Some(delimiter), None) = (words.next(), words.next()) else {
        return Err(refused);
    };
    let unsafe_byte = delimiter
        .bytes()
        .any(|byte| UNSAFE_DELIMITER_BYTES.contains(&byte));
    let opens_comment = ["#", "--", "/*"]
        .iter()
        .any(|opener| delimiter.starts_with(opener));

    if unsafe_byte || opens_comment {
        return Err(refused);
    }

    Ok((end, delimiter))
}
