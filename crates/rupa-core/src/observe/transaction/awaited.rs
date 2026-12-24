//! Awaiting inside a transaction: [`TransactionGuard::awaited`].

use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

use pin_project_lite::pin_project;

use super::guard::{Observation, TransactionGuard};
use crate::observe::signals::Signals;

impl TransactionGuard {
    /// Awaits `run`, whose statements belong to the transaction.
    pub fn awaited<F: Future>(&self, run: F) -> impl Future<Output = F::Output> {
        self.0.awaited(run)
    }
}

impl<S: Signals> Observation<S> {
    /// See [`TransactionGuard::awaited`].
    pub(in crate::observe) fn awaited<F: Future>(&self, run: F) -> Within<'_, F, S> {
        Within {
            run,
            transaction: self,
        }
    }
}

pin_project! {
    /// A future whose polls run inside a transaction's span.
    #[must_use = "futures do nothing unless polled"]
    pub(in crate::observe) struct Within<'g, F, S>
    where
        S: Signals,
    {
        #[pin]
        run: F,
        transaction: &'g Observation<S>,
    }
}

impl<F: Future, S: Signals> Future for Within<'_, F, S> {
    type Output = F::Output;

    #[cfg_attr(
        not(any(feature = "tracing", feature = "log", feature = "metrics")),
        inline(always)
    )]
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<F::Output> {
        let this = self.project();

        if !S::LISTENS {
            return this.run.poll(cx);
        }

        this.transaction.within(|| this.run.poll(cx))
    }
}
