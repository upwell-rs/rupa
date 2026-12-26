//! What a [`Report`] says about a statement: the [`Work`] that `now` and
//! `awaited` run.

use super::info::{SqlText, StatementInfo};
use super::report::Report;
use super::slow::Slow;
use crate::observe::Work;

impl Report {
    /// What is reported about the statement `info` describes, which `slow`
    /// would count as a slow one.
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
