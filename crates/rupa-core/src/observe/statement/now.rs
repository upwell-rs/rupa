//! `now`: observing a statement a sync driver sends.

use super::info::StatementInfo;
use super::report::Report;
use super::slow::Slow;
use crate::exec::ExecError;
use crate::observe::Work;

impl Report {
    /// Runs `run`, which sends the statement `info` describes, and reports it
    /// as [`now`] does.
    pub fn now<T, E: ExecError>(
        self,
        info: StatementInfo<'_>,
        slow: Slow,
        run: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        self.work(info, slow).now(run)
    }
}

/// Runs `run`, which sends the statement `info` describes, and reports it. A
/// panic in `run` is reported as a cancelled statement.
pub fn now<T, E: ExecError>(
    info: StatementInfo<'_>,
    slow: Slow,
    run: impl FnOnce() -> Result<T, E>,
) -> Result<T, E> {
    Work::Statement { info, slow }.now(run)
}
