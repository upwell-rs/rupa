//! [`Signals`]: who listens to observations, and [`emit`], the one way out.

#[cfg(not(feature = "tracing"))]
use std::marker::PhantomData;

use super::StatementInfo;
use super::event::{Event, Level};
use crate::dialect::DialectId;

/// The signals this build reports to.
#[cfg(not(feature = "tracing"))]
pub(super) type Active = Silent;
/// The signals this build reports to.
#[cfg(feature = "tracing")]
pub(super) type Active = super::spans::Spans;

/// Where observations go. An implementation is the only code that names a
/// tracing or logging crate.
///
/// [`write`](Self::write) is the only method that produces log output, so an
/// implementation with several crates to choose from picks one there and an
/// event is never written twice. A crate that also logs the spans it creates
/// must return a disabled span as long as nothing subscribes to spans.
pub(super) trait Signals {
    /// Where an observation keeps its state: nowhere, when nothing listens.
    type Held<T>: Held<T>;
    /// The span of a statement or transaction.
    type Span;

    /// Keeps what `open` returns, or does not call it when nothing listens.
    fn hold<T>(open: impl FnOnce() -> T) -> Self::Held<T>;

    /// A span for a statement that starts now, a child of the entered one.
    fn statement_span(info: &StatementInfo<'_>) -> Self::Span;

    /// A span for a transaction or savepoint that opened, a child of the
    /// entered one.
    fn transaction_span(dialect: DialectId, depth: u32) -> Self::Span;

    /// Runs `run` with `span` entered.
    fn within<T>(span: &Self::Span, run: impl FnOnce() -> T) -> T;

    /// Records how the work of `span` ended on the span itself.
    fn record(span: &Self::Span, event: &Event<'_>);

    /// Writes `event` to the active crate, once. Called by [`emit`] only.
    fn write(level: Level, target: &'static str, event: &Event<'_>);
}

/// Emits `event`: the entry point of all log output, whatever it is about.
pub(super) fn emit<S: Signals>(event: &Event<'_>) {
    S::write(event.level(), event.target(), event);
}

/// What an observation kept, if it kept anything.
pub(super) trait Held<T> {
    /// The kept state.
    fn get(&self) -> Option<&T>;

    /// The kept state, to change it.
    fn get_mut(&mut self) -> Option<&mut T>;

    /// Moves the kept state out; nothing is kept afterwards.
    fn take(&mut self) -> Option<T>;
}

impl<T> Held<T> for Option<T> {
    fn get(&self) -> Option<&T> {
        self.as_ref()
    }

    fn get_mut(&mut self) -> Option<&mut T> {
        self.as_mut()
    }

    fn take(&mut self) -> Option<T> {
        self.take()
    }
}

/// Keeps nothing and takes no space.
#[cfg(not(feature = "tracing"))]
pub(super) struct Nothing<T>(PhantomData<fn() -> T>);

#[cfg(not(feature = "tracing"))]
impl<T> Held<T> for Nothing<T> {
    fn get(&self) -> Option<&T> {
        None
    }

    fn get_mut(&mut self) -> Option<&mut T> {
        None
    }

    fn take(&mut self) -> Option<T> {
        None
    }
}

/// Nothing listens: observations keep nothing and only run what they wrap.
#[cfg(not(feature = "tracing"))]
pub(super) struct Silent;

#[cfg(not(feature = "tracing"))]
impl Signals for Silent {
    type Held<T> = Nothing<T>;
    type Span = ();

    fn hold<T>(_open: impl FnOnce() -> T) -> Nothing<T> {
        Nothing(PhantomData)
    }

    fn statement_span(_info: &StatementInfo<'_>) {}

    fn transaction_span(_dialect: DialectId, _depth: u32) {}

    fn within<T>(_span: &(), run: impl FnOnce() -> T) -> T {
        run()
    }

    fn record(_span: &(), _event: &Event<'_>) {}

    fn write(_level: Level, _target: &'static str, _event: &Event<'_>) {}
}
