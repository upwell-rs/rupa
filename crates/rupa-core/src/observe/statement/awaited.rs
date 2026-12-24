//! `awaited`: observing a statement an async driver sends.

use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, ready};

use pin_project_lite::pin_project;

use super::info::StatementInfo;
use super::observation::Observation;
use super::report::Report;
use super::slow::Slow;
use crate::exec::ExecError;
use crate::observe::event::StatementEnd;
use crate::observe::signals::{Active, Held, Signals};

impl Report {
    /// Awaits `run`, which sends the statement `info` describes: observed, as
    /// [`awaited`] does, or only awaited.
    pub fn awaited<T, E: ExecError>(
        self,
        info: StatementInfo<'_>,
        slow: Slow,
        run: impl Future<Output = Result<T, E>>,
    ) -> impl Future<Output = Result<T, E>> {
        match self {
            Self::Observed => Observed::<_, Active>::new(info, slow, run),
            Self::Unobserved => Observed::unobserved(run),
        }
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
    Observed::<_, Active>::new(info, slow, run)
}

pin_project! {
    /// The future of [`awaited`], reporting to `S`. The span is entered for
    /// each poll and never held across one.
    #[must_use = "futures do nothing unless polled"]
    pub(in crate::observe) struct Observed<'a, F, S>
    where
        S: Signals,
    {
        #[pin]
        run: F,
        observation: Observation<'a, S>,
    }
}

impl<'a, F, S: Signals> Observed<'a, F, S> {
    /// Observes `run`.
    pub(in crate::observe) fn new(info: StatementInfo<'a>, slow: Slow, run: F) -> Self {
        Self {
            run,
            observation: Observation::new(info, slow),
        }
    }

    /// Only awaits `run`.
    pub(in crate::observe) fn unobserved(run: F) -> Self {
        Self {
            run,
            observation: Observation(S::Held::none()),
        }
    }
}

impl<T, E, F, S> Future for Observed<'_, F, S>
where
    E: ExecError,
    F: Future<Output = Result<T, E>>,
    S: Signals,
{
    type Output = Result<T, E>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.project();
        let result = ready!(this.observation.within(|| this.run.poll(cx)));

        this.observation.finish(StatementEnd::of(&result));

        Poll::Ready(result)
    }
}
