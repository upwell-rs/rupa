//! [`TransactionGuard`]: a transaction or savepoint from its opening to its
//! end.

use crate::dialect::DialectId;
use crate::observe::Failure;
use crate::observe::event::{Event, TransactionEnd, TransactionStep};
use crate::observe::running::Running;
use crate::observe::signals::{Active, Held, Signals};

/// An open transaction or savepoint being observed. Dropped without being
/// marked [`committed`](Self::committed),
/// [`rolled_back`](Self::rolled_back) or [`failed`](Self::failed), it is
/// reported as dropped.
#[must_use = "a guard dropped at once reports the transaction as dropped"]
pub struct TransactionGuard(pub(super) Observation<Active>);

impl TransactionGuard {
    /// Observes a transaction (`depth == 0`) or savepoint about to open. A
    /// savepoint opened [`within`](Self::within) another guard belongs to it.
    pub fn open(dialect: DialectId, depth: u32) -> Self {
        Self(Observation::open(dialect, depth))
    }

    /// Observes no transaction: it only runs what it is given.
    pub fn none() -> Self {
        Self(Observation(<Active as Signals>::Held::none()))
    }

    /// Runs `run`, whose statements belong to the transaction.
    pub fn within<T>(&self, run: impl FnOnce() -> T) -> T {
        self.0.within(run)
    }

    /// Runs `run` [`within`](Self::within) `guard`, if there is one.
    pub(crate) fn within_any<T>(guard: Option<&Self>, run: impl FnOnce() -> T) -> T {
        match guard.and_then(|guard| guard.0.0.get()) {
            Some(open) => open.running.within(run),
            None => run(),
        }
    }

    /// Whether the transaction is reported to anything: always `false` in a
    /// build without a feature that listens.
    pub(crate) fn listens(&self) -> bool {
        self.0.0.get().is_some()
    }

    /// Reports that the transaction was committed or the savepoint released.
    #[cfg_attr(
        not(any(feature = "tracing", feature = "log", feature = "metrics")),
        inline
    )]
    pub fn committed(&mut self) {
        self.0.finish(TransactionEnd::Committed);
    }

    /// Reports that the transaction or savepoint was rolled back.
    #[cfg_attr(
        not(any(feature = "tracing", feature = "log", feature = "metrics")),
        inline
    )]
    pub fn rolled_back(&mut self) {
        self.0.finish(TransactionEnd::RolledBack);
    }

    /// Reports that `step` of the transaction failed with `error`. How the
    /// connection gets rid of the transaction afterwards is not reported.
    pub fn failed<E: Failure>(&mut self, step: TransactionStep, error: &E) {
        self.0.finish(TransactionEnd::Failed {
            step,
            kind: error.failure_kind(),
        });
    }
}

/// The state of a [`TransactionGuard`], reporting to `S`.
pub(in crate::observe) struct Observation<S: Signals>(S::Held<Open<S>>);

/// What an [`Observation`] keeps while something listens.
pub(in crate::observe) struct Open<S: Signals> {
    dialect: DialectId,
    depth: u32,
    running: Running<S>,
}

impl<S: Signals> Observation<S> {
    /// See [`TransactionGuard::open`].
    pub(in crate::observe) fn open(dialect: DialectId, depth: u32) -> Self {
        Self(S::hold(|| Open {
            dialect,
            depth,
            running: Running::start(S::transaction_span(dialect, depth)),
        }))
    }

    /// See [`TransactionGuard::within`].
    pub(in crate::observe) fn within<T>(&self, run: impl FnOnce() -> T) -> T {
        match self.0.get() {
            Some(open) => open.running.within(run),
            None => run(),
        }
    }

    /// Reports the transaction if it was not reported yet.
    pub(in crate::observe) fn finish(&mut self, end: TransactionEnd) {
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
