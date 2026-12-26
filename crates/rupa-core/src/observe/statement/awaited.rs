//! `awaited`: observing a statement an async driver sends.

use std::future::Future;

use super::info::StatementInfo;
use super::report::Report;
use super::slow::Slow;
use crate::exec::ExecError;
use crate::observe::Work;

impl Report {
    /// Awaits `run`, which sends the statement `info` describes, and reports
    /// it as [`awaited`] does.
    pub fn awaited<T, E: ExecError>(
        self,
        info: StatementInfo<'_>,
        slow: Slow,
        run: impl Future<Output = Result<T, E>>,
    ) -> impl Future<Output = Result<T, E>> {
        self.work(info, slow).awaited(run)
    }
}

/// Awaits `run`, which sends the statement `info` describes, and reports it.
///
/// The statement starts with the first poll. Dropped after that and before
/// `run` is ready, it is reported as cancelled; dropped before, nothing was
/// sent and nothing is reported.
pub fn awaited<T, E: ExecError>(
    info: StatementInfo<'_>,
    slow: Slow,
    run: impl Future<Output = Result<T, E>>,
) -> impl Future<Output = Result<T, E>> {
    Work::Statement { info, slow }.awaited(run)
}
