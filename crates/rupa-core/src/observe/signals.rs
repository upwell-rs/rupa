//! [`Signals`]: who listens to observations, and [`report`], the one way out.

use super::Work;
use super::event::{Event, Level};
use crate::dialect::DialectId;

/// The signals this build reports to.
#[cfg(not(any(feature = "tracing", feature = "log", feature = "metrics")))]
pub(super) type Active = super::silent::Silent;
/// The signals this build reports to.
#[cfg(all(feature = "metrics", not(any(feature = "tracing", feature = "log"))))]
pub(super) type Active = super::measured::Measured;
/// The signals this build reports to.
#[cfg(all(feature = "log", not(feature = "tracing")))]
pub(super) type Active = super::records::Records;
/// The signals this build reports to.
#[cfg(feature = "tracing")]
pub(super) type Active = super::spans::Spans;

/// Where observations go. An implementation is the only code that names a
/// tracing or logging crate.
///
/// [`write`](Self::write) is the only method that produces log output, so an
/// implementation with several crates to choose from picks one there and an
/// event is never written twice. Metrics are no log output: `meters` counts
/// every event beside these signals. A crate that also logs the spans it creates
/// must return a disabled span as long as nothing subscribes to spans.
pub(super) trait Signals {
    /// Where an observation keeps its state: nowhere, when nothing listens.
    type Held<T>: Held<T>;
    /// The span of a piece of work or a transaction.
    type Span;

    /// Whether anything is told about observed work. Where nothing is, a call
    /// that would only be observed is run as it is.
    const LISTENS: bool;

    /// Keeps what `open` returns, or does not call it when nothing listens.
    fn hold<T>(open: impl FnOnce() -> T) -> Self::Held<T>;

    /// A span for work that starts now, a child of the entered one.
    fn work_span(work: &Work<'_>) -> Self::Span;

    /// A span for a transaction or savepoint that opens, a child of the
    /// entered one.
    fn transaction_span(dialect: DialectId, depth: u32) -> Self::Span;

    /// Runs `run` with `span` entered.
    fn within<T>(span: &Self::Span, run: impl FnOnce() -> T) -> T;

    /// Records how the work of `span` ended on the span itself.
    fn record(span: &Self::Span, event: &Event<'_>);

    /// Writes `event` to the active crate, once. Called by [`emit`] only.
    fn write(level: Level, target: &'static str, event: &Event<'_>);
}

/// Reports `event`: the entry point of everything that is said, whatever it
/// is about. It is emitted inside `span`, if there is one, and then counted
/// outside it.
pub(super) fn report<S: Signals>(span: Option<&S::Span>, event: &Event<'_>) {
    match span {
        Some(span) => S::within(span, || emit::<S>(event)),
        None => emit::<S>(event),
    }

    #[cfg(feature = "metrics")]
    super::meters::count(event);
}

/// Emits `event`, if it is one to write: the entry point of all log output,
/// whatever it is about.
pub(super) fn emit<S: Signals>(event: &Event<'_>) {
    if let Some(level) = event.level() {
        S::write(level, event.target(), event);
    }
}

/// What an observation kept, if it kept anything.
pub(super) trait Held<T> {
    /// Nothing, whoever listens.
    fn none() -> Self;

    /// The kept state.
    fn get(&self) -> Option<&T>;

    /// The kept state, to change it.
    fn get_mut(&mut self) -> Option<&mut T>;

    /// Moves the kept state out; nothing is kept afterwards.
    fn take(&mut self) -> Option<T>;
}

impl<T> Held<T> for Option<T> {
    fn none() -> Self {
        None
    }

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
