//! [`Observation`]: one statement from its start to its end.

use super::info::StatementInfo;
use super::slow::Slow;
use crate::observe::event::{Event, StatementEnd};
use crate::observe::running::Running;
use crate::observe::signals::{Held, Signals};

/// One statement being observed. Dropped after it started and before it is
/// finished, it reports the statement as cancelled.
pub(in crate::observe) struct Observation<'a, S: Signals>(pub(super) S::Held<Open<'a, S>>);

/// What an [`Observation`] keeps while something listens.
pub(in crate::observe) struct Open<'a, S: Signals> {
    info: StatementInfo<'a>,
    slow: Slow,
    /// `None` until the statement starts.
    running: Option<Running<S>>,
}

impl<'a, S: Signals> Observation<'a, S> {
    /// Observes the statement `info` describes, once it starts.
    pub(super) fn new(info: StatementInfo<'a>, slow: Slow) -> Self {
        Self(S::hold(|| Open {
            info,
            slow,
            running: None,
        }))
    }

    /// Runs a part of the statement inside its span, starting the statement
    /// if this is the first part.
    pub(super) fn within<T>(&mut self, run: impl FnOnce() -> T) -> T {
        let Some(open) = self.0.get_mut() else {
            return run();
        };

        open.running
            .get_or_insert_with(|| Running::start(S::statement_span(&open.info)))
            .within(run)
    }

    /// Reports the statement if it started and was not reported yet.
    pub(super) fn finish(&mut self, end: StatementEnd) {
        let Some(Open {
            info,
            slow,
            running: Some(running),
        }) = self.0.take()
        else {
            return;
        };

        running.end(|elapsed| Event::Statement {
            info,
            end,
            elapsed,
            slow: slow.includes(elapsed),
        });
    }
}

impl<S: Signals> Drop for Observation<'_, S> {
    fn drop(&mut self) {
        self.finish(StatementEnd::Cancelled);
    }
}
