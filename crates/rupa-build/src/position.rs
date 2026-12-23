//! A place in a source file, as errors name it.

use std::fmt;

use proc_macro2::Span;

/// Where something is written in a source file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct SourcePosition {
    /// The line, from 1.
    pub line: u32,
    /// The column in characters, from 1.
    pub column: u32,
}

impl SourcePosition {
    /// Where `span`, of a source that was parsed, starts.
    pub(crate) fn of(span: Span) -> Self {
        let start = span.start();
        let counted = |count| u32::try_from(count).unwrap_or(u32::MAX);

        Self {
            line: counted(start.line),
            column: counted(start.column).saturating_add(1),
        }
    }
}

impl fmt::Display for SourcePosition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.line, self.column)
    }
}
