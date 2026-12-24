//! [`Silent`]: the signals of a build in which nothing listens.

use std::marker::PhantomData;

use super::Work;
use super::event::{Event, Level};
use super::signals::{Held, Signals};
use crate::dialect::DialectId;

/// Keeps nothing and takes no space.
pub(super) struct Nothing<T>(PhantomData<fn() -> T>);

impl<T> Held<T> for Nothing<T> {
    fn none() -> Self {
        Self(PhantomData)
    }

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
pub(super) struct Silent;

impl Signals for Silent {
    type Held<T> = Nothing<T>;
    type Span = ();

    const LISTENS: bool = false;

    fn hold<T>(_open: impl FnOnce() -> T) -> Nothing<T> {
        Nothing::none()
    }

    fn work_span(_work: &Work<'_>) {}

    fn transaction_span(_dialect: DialectId, _depth: u32) {}

    fn within<T>(_span: &(), run: impl FnOnce() -> T) -> T {
        run()
    }

    fn record(_span: &(), _event: &Event<'_>) {}

    fn write(_level: Level, _target: &'static str, _event: &Event<'_>) {}
}
