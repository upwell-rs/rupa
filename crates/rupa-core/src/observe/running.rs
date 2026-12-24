//! [`Running`]: observed work that has started and not ended.

use std::time::{Duration, Instant};

use super::clock;
use super::event::Event;
#[cfg(feature = "metrics")]
use super::meters;
use super::signals::{Signals, emit};

/// Work in progress: when it started, and its span.
pub(super) struct Running<S: Signals> {
    since: Instant,
    span: S::Span,
}

impl<S: Signals> Running<S> {
    /// Starts the clock of work whose span is `span`.
    pub(super) fn start(span: S::Span) -> Self {
        Self {
            since: clock::read(),
            span,
        }
    }

    /// Runs a part of the work inside its span.
    pub(super) fn within<T>(&self, run: impl FnOnce() -> T) -> T {
        S::within(&self.span, run)
    }

    /// Ends the work and reports the event `describe` makes of its duration,
    /// inside the span. Metrics count it outside, so that nothing the span
    /// holds can end up in a label.
    pub(super) fn end<'a>(self, describe: impl FnOnce(Duration) -> Event<'a>) {
        let event = describe(clock::read().duration_since(self.since));

        S::record(&self.span, &event);
        self.within(|| emit::<S>(&event));
        #[cfg(feature = "metrics")]
        meters::count(&event);
    }
}
