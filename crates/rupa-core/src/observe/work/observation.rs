//! [`Observation`]: one piece of work from its start to its end.

use super::Work;
use crate::observe::event::End;
use crate::observe::running::Running;
use crate::observe::signals::{Held, Signals};

/// One piece of work being observed. Dropped after it started and before it
/// is finished, it reports the work as cancelled.
pub(in crate::observe) struct Observation<'a, S: Signals>(S::Held<Open<'a, S>>);

/// What an [`Observation`] keeps while something listens.
pub(in crate::observe) struct Open<'a, S: Signals> {
    work: Work<'a>,
    /// `None` until the work starts.
    running: Option<Running<S>>,
}

impl<'a, S: Signals> Observation<'a, S> {
    /// Observes `work`, once it starts.
    pub(super) fn new(work: Work<'a>) -> Self {
        Self(S::hold(|| Open {
            work,
            running: None,
        }))
    }

    /// Runs a part of the work inside its span, starting the work if this is
    /// the first part.
    pub(super) fn within<T>(&mut self, run: impl FnOnce() -> T) -> T {
        let Some(open) = self.0.get_mut() else {
            return run();
        };

        open.running
            .get_or_insert_with(|| Running::start(S::work_span(&open.work)))
            .within(run)
    }

    /// Reports the work if it started and was not reported yet.
    pub(super) fn finish(&mut self, end: End) {
        let Some(Open {
            work,
            running: Some(running),
        }) = self.0.take()
        else {
            return;
        };

        running.end(|elapsed| work.ended(end, elapsed));
    }
}

impl<S: Signals> Drop for Observation<'_, S> {
    fn drop(&mut self) {
        self.finish(End::Cancelled);
    }
}
