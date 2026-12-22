//! What a statement that can't be folded is told by.

use std::error::Error;
use std::fmt;
use std::sync::Arc;

use sqlparser::tokenizer::TokenizerError;

use crate::fold::SqlStatement;

/// SQL that isn't made of words, numbers and strings the engine knows.
#[must_use]
#[derive(Debug, Clone)]
pub struct SyntaxError(Arc<TokenizerError>);

impl fmt::Display for SyntaxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the SQL can't be split into words")
    }
}

impl Error for SyntaxError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(self.0.as_ref())
    }
}

impl SyntaxError {
    pub(super) fn new(error: TokenizerError) -> Self {
        Self(Arc::new(error))
    }
}

impl SqlStatement {
    /// The statement `text`, which starts on the line `line`, from 0.
    pub(super) fn new(line: usize, text: &str) -> Self {
        Self {
            line: u32::try_from(line).unwrap_or(u32::MAX).saturating_add(1),
            text: text.trim_end().to_owned(),
        }
    }

    /// The line of `script` with the byte `at`, where no statement can be
    /// told from the next.
    pub(super) fn at(script: &str, at: usize) -> Self {
        let before = script.get(..at).unwrap_or(script);
        let start = before.rfind('\n').map_or(0, |end| end + 1);
        let line = before.matches('\n').count();

        Self::new(
            line,
            script[start..]
                .lines()
                .next()
                .unwrap_or_default()
                .trim_start(),
        )
    }
}
