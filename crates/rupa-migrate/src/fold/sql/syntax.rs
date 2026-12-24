//! What a statement that can't be folded is told by.

use std::error::Error;
use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use sqlparser::tokenizer::TokenizerError;

use super::mask::masked;
use super::script::grammar;
use crate::Engine;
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
    /// `error` without what some messages quote of the SQL after a colon,
    /// which may be part of a literal.
    pub(super) fn new(mut error: TokenizerError) -> Self {
        if let Some(colon) = error.message.find(':') {
            error.message.truncate(colon);
        }

        Self(Arc::new(error))
    }
}

impl SqlStatement {
    /// The statement at `range` of the script `script` of `engine`, which starts on the line `line`,
    /// from 0.
    pub(super) fn new(engine: Engine, script: &str, line: usize, range: Range<usize>) -> Self {
        Self {
            line: u32::try_from(line).unwrap_or(u32::MAX).saturating_add(1),
            text: script[range.clone()].trim_end().to_owned(),
            shown: masked(grammar(engine), script, range),
        }
    }

    /// The line of `script` with the byte `at`, where no statement can be
    /// told from the next.
    pub(super) fn at(engine: Engine, script: &str, at: usize) -> Self {
        let before = script.get(..at).unwrap_or(script);
        let start = before.rfind('\n').map_or(0, |end| end + 1);
        let line = before.matches('\n').count();

        let rest = script[start..].lines().next().unwrap_or_default();
        let end = start + rest.len();
        let start = end - rest.trim_start().len();

        Self::new(engine, script, line, start..end)
    }
}
