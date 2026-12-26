//! `Work::awaited`: observing a future that does the work.

use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, ready};

use pin_project_lite::pin_project;

use super::Work;
use super::observation::Observation;
use crate::observe::Failure;
use crate::observe::event::End;
use crate::observe::inline::inline_when_silent;
use crate::observe::signals::{Active, Signals};

impl Work<'_> {
    /// Awaits `run`, which does the work, and reports it.
    ///
    /// The work starts with the first poll. Dropped after that and before
    /// `run` is ready, it is reported as cancelled; dropped before, nothing
    /// was done and nothing is reported.
    pub fn awaited<T, E: Failure>(
        self,
        run: impl Future<Output = Result<T, E>>,
    ) -> impl Future<Output = Result<T, E>> {
        Observed::<_, Active>::new(self, run)
    }
}

pin_project! {
    /// The future of [`Work::awaited`], reporting to `S`. The span is entered
    /// for each poll and never held across one.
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
    /// Observes `run`, which does `work`.
    pub(in crate::observe) fn new(work: Work<'a>, run: F) -> Self {
        Self {
            run,
            observation: Observation::new(work),
        }
    }
}

impl<T, E, F, S> Future for Observed<'_, F, S>
where
    E: Failure,
    F: Future<Output = Result<T, E>>,
    S: Signals,
{
    type Output = Result<T, E>;

    inline_when_silent! {
        fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
            let this = self.project();

            if !S::LISTENS {
                return this.run.poll(cx);
            }

            let result = ready!(this.observation.within(|| this.run.poll(cx)));

            this.observation.finish(End::of(&result));

            Poll::Ready(result)
        }
    }
}
