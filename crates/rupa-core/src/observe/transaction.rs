//! Observing a transaction or savepoint from its opening to its end:
//! [`TransactionGuard`].

#[cfg(feature = "async")]
use std::future::Future;
#[cfg(feature = "async")]
use std::pin::Pin;
#[cfg(feature = "async")]
use std::task::{Context, Poll};

#[cfg(feature = "async")]
use pin_project_lite::pin_project;

use super::event::{Event, TransactionEnd};
use super::running::Running;
use super::signals::{Active, Held, Signals};
use crate::dialect::DialectId;

/// An open transaction or savepoint being observed. Dropped without being
/// marked [`committed`](Self::committed) or
/// [`rolled_back`](Self::rolled_back), it is reported as dropped.
#[must_use = "a guard dropped at once reports the transaction as dropped"]
pub struct TransactionGuard(Observation<Active>);

impl TransactionGuard {
    /// Observes a transaction (`depth == 0`) or savepoint that just opened. A
    /// savepoint opened [`within`](Self::within) another guard belongs to it.
    pub fn open(dialect: DialectId, depth: u32) -> Self {
        Self(Observation::open(dialect, depth))
    }

    /// Runs `run`, whose statements belong to the transaction.
    pub fn within<T>(&self, run: impl FnOnce() -> T) -> T {
        self.0.within(run)
    }

    /// Awaits `run`, whose statements belong to the transaction.
    #[cfg(feature = "async")]
    pub fn awaited<F: Future>(&self, run: F) -> impl Future<Output = F::Output> {
        self.0.awaited(run)
    }

    /// Reports that the transaction was committed or the savepoint released.
    pub fn committed(&mut self) {
        self.0.finish(TransactionEnd::Committed);
    }

    /// Reports that the transaction or savepoint was rolled back.
    pub fn rolled_back(&mut self) {
        self.0.finish(TransactionEnd::RolledBack);
    }
}

/// The state of a [`TransactionGuard`], reporting to `S`.
pub(super) struct Observation<S: Signals>(S::Held<Open<S>>);

/// What an [`Observation`] keeps while something listens.
pub(super) struct Open<S: Signals> {
    dialect: DialectId,
    depth: u32,
    running: Running<S>,
}

impl<S: Signals> Observation<S> {
    /// See [`TransactionGuard::open`].
    pub(super) fn open(dialect: DialectId, depth: u32) -> Self {
        Self(S::hold(|| Open {
            dialect,
            depth,
            running: Running::start(S::transaction_span(dialect, depth)),
        }))
    }

    /// See [`TransactionGuard::within`].
    pub(super) fn within<T>(&self, run: impl FnOnce() -> T) -> T {
        match self.0.get() {
            Some(open) => open.running.within(run),
            None => run(),
        }
    }

    /// See [`TransactionGuard::awaited`].
    #[cfg(feature = "async")]
    pub(super) fn awaited<F: Future>(&self, run: F) -> Within<'_, F, S> {
        Within {
            run,
            transaction: self,
        }
    }

    /// Reports the transaction if it was not reported yet.
    pub(super) fn finish(&mut self, end: TransactionEnd) {
        let Some(Open {
            dialect,
            depth,
            running,
        }) = self.0.take()
        else {
            return;
        };

        running.end(|elapsed| Event::Transaction {
            dialect,
            depth,
            end,
            elapsed,
        });
    }
}

impl<S: Signals> Drop for Observation<S> {
    fn drop(&mut self) {
        self.finish(TransactionEnd::Dropped);
    }
}

#[cfg(feature = "async")]
pin_project! {
    /// A future whose polls run inside a transaction's span.
    #[must_use = "futures do nothing unless polled"]
    pub(super) struct Within<'g, F, S>
    where
        S: Signals,
    {
        #[pin]
        run: F,
        transaction: &'g Observation<S>,
    }
}

#[cfg(feature = "async")]
impl<F: Future, S: Signals> Future for Within<'_, F, S> {
    type Output = F::Output;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<F::Output> {
        let this = self.project();

        this.transaction.within(|| this.run.poll(cx))
    }
}
