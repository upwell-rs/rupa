//! [`Running`]: observed work that has started and not ended.

use std::time::{Duration, Instant};

use super::clock;
use super::event::Event;
use super::signals::{Signals, report};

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

    /// Ends the work and reports the event `describe` makes of its duration:
    /// emitted inside the span, counted outside it, so that no label rupa
    /// sets holds anything of the span. A recorder that adds the fields of
    /// entered spans as labels still adds those of the spans around this one.
    pub(super) fn end<'a>(self, describe: impl FnOnce(Duration) -> Event<'a>) {
        let event = describe(clock::read().duration_since(self.since));

        S::record(&self.span, &event);
        report::<S>(Some(&self.span), &event);
    }
}
