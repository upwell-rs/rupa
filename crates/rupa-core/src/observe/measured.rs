//! [`Measured`]: the signals of a build in which only metrics listen.

use super::Work;
use super::event::{Event, Level};
use super::signals::Signals;
use crate::dialect::DialectId;

/// Keeps what an observation needs to be timed and writes nothing: no span is
/// made and no text is built.
pub(super) struct Measured;

impl Signals for Measured {
    type Held<T> = Option<T>;
    type Span = ();

    const LISTENS: bool = true;

    fn hold<T>(open: impl FnOnce() -> T) -> Option<T> {
        Some(open())
    }

    fn work_span(_work: &Work<'_>) {}

    fn transaction_span(_dialect: DialectId, _depth: u32) {}

    fn within<T>(_span: &(), run: impl FnOnce() -> T) -> T {
        run()
    }

    fn record(_span: &(), _event: &Event<'_>) {}

    fn write(_level: Level, _target: &'static str, _event: &Event<'_>) {}
}
