//! `now`: observing a statement a sync driver sends.

use super::info::StatementInfo;
use super::observation::Observation;
use super::report::Report;
use super::slow::Slow;
use crate::exec::ExecError;
use crate::observe::event::StatementEnd;
use crate::observe::signals::{Active, Signals};

impl Report {
    /// Runs `run`, which sends the statement `info` describes: observed, as
    /// [`now`] does, or only run.
    pub fn now<T, E: ExecError>(
        self,
        info: StatementInfo<'_>,
        slow: Slow,
        run: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        match self {
            Self::Observed => now(info, slow, run),
            Self::Unobserved => run(),
        }
    }
}

/// Runs `run`, which sends the statement `info` describes, and reports it. A
/// panic in `run` is reported as a cancelled statement.
pub fn now<T, E: ExecError>(
    info: StatementInfo<'_>,
    slow: Slow,
    run: impl FnOnce() -> Result<T, E>,
) -> Result<T, E> {
    run_now::<Active, _, _>(info, slow, run)
}

/// [`now`], reporting to `S`.
pub(in crate::observe) fn run_now<S: Signals, T, E: ExecError>(
    info: StatementInfo<'_>,
    slow: Slow,
    run: impl FnOnce() -> Result<T, E>,
) -> Result<T, E> {
    let mut observation = Observation::<S>::new(info, slow);
    let result = observation.within(run);

    observation.finish(StatementEnd::of(&result));

    result
}
