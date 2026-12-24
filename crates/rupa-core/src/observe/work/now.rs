//! `Work::now`: observing a call that returns when the work is done.

use super::Work;
use super::observation::Observation;
use crate::observe::Failure;
use crate::observe::event::End;
use crate::observe::signals::{Active, Signals};

impl Work<'_> {
    /// Runs `run`, which does the work, and reports it. A panic in `run` is
    /// reported as cancelled work.
    pub fn now<T, E: Failure>(self, run: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
        run_now::<Active, _, _>(self, run)
    }
}

/// [`Work::now`], reporting to `S`.
#[cfg_attr(
    not(any(feature = "tracing", feature = "log", feature = "metrics")),
    inline
)]
pub(in crate::observe) fn run_now<S: Signals, T, E: Failure>(
    work: Work<'_>,
    run: impl FnOnce() -> Result<T, E>,
) -> Result<T, E> {
    if !S::LISTENS {
        return run();
    }

    let mut observation = Observation::<S>::new(work);
    let result = observation.within(run);

    observation.finish(End::of(&result));

    result
}
