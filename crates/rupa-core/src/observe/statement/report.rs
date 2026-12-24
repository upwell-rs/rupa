//! [`Report`]: how much of a driver's statement is reported.

use super::info::{SqlText, StatementInfo};

/// How much of a statement is reported. Its `now` (sync) and `awaited`
/// (async) observe the call that sends the statement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Report {
    /// Everything that may be reported.
    Observed,
    /// Everything but its text: a statement of a migration.
    WithoutText,
}

impl Report {
    /// What is reported about the statement `info` describes.
    #[cfg(any(feature = "sync", feature = "async"))]
    pub(super) const fn of(self, info: StatementInfo<'_>) -> StatementInfo<'_> {
        match self {
            Self::Observed => info,
            Self::WithoutText => StatementInfo {
                sql: SqlText::Runtime,
                ..info
            },
        }
    }
}
