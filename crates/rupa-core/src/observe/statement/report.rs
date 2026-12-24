//! [`Report`]: how much of a driver's statement is reported.

#[cfg(any(feature = "sync", feature = "async"))]
use super::info::SqlText;
use super::info::StatementInfo;
#[cfg(any(feature = "sync", feature = "async"))]
use super::slow::Slow;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::observe::Work;

/// How much of a statement is reported. Its `now` (sync) and `awaited`
/// (async) observe the call that sends the statement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Report {
    /// Everything that may be reported.
    Observed,
    /// Everything but its text: a statement of a migration. It never counts as
    /// slow, as a pool's threshold is about the application's statements.
    WithoutText,
}

impl Report {
    /// What is reported about the statement `info` describes, which `slow`
    /// would count as a slow one.
    #[cfg(any(feature = "sync", feature = "async"))]
    pub(super) fn work(self, info: StatementInfo<'_>, slow: Slow) -> Work<'_> {
        match self {
            Self::Observed => Work::Statement { info, slow },
            Self::WithoutText => Work::Statement {
                info: StatementInfo {
                    sql: SqlText::Runtime,
                    ..info
                },
                slow: Slow::default(),
            },
        }
    }
}
