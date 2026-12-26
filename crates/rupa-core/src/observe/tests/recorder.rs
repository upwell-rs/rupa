//! Signals that record what they are told, per thread.

use std::cell::RefCell;

use crate::dialect::DialectId;
use crate::observe::Work;
use crate::observe::event::{Event, Level};
use crate::observe::signals::Signals;

/// An event as it was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Written {
    pub level: Level,
    pub target: &'static str,
    /// The event's text, with `<time>` for the duration.
    pub text: String,
    /// The entered spans, outermost first.
    pub spans: Vec<String>,
}

/// What this thread's recorder was told.
#[derive(Default)]
struct Recorded {
    entered: Vec<String>,
    ended: Vec<String>,
    written: Vec<Written>,
}

thread_local! {
    static RECORDED: RefCell<Recorded> = RefCell::default();
}

/// The innermost entered span, left when dropped.
struct Entered;

impl Drop for Entered {
    fn drop(&mut self) {
        RECORDED.with_borrow_mut(|recorded| recorded.entered.pop());
    }
}

/// Signals that listen to everything.
pub(super) struct Recorder;

impl Recorder {
    /// The spans entered right now, outermost first.
    pub(super) fn entered() -> Vec<String> {
        RECORDED.with_borrow(|recorded| recorded.entered.clone())
    }

    /// The spans whose end was recorded.
    pub(super) fn ended() -> Vec<String> {
        RECORDED.with_borrow(|recorded| recorded.ended.clone())
    }

    /// The level and text of each event written so far.
    pub(super) fn texts() -> Vec<(Level, String)> {
        Self::written()
            .into_iter()
            .map(|event| (event.level, event.text))
            .collect()
    }

    /// The events written so far.
    pub(super) fn written() -> Vec<Written> {
        RECORDED.with_borrow(|recorded| recorded.written.clone())
    }
}

impl Signals for Recorder {
    type Held<T> = Option<T>;
    type Span = String;

    const LISTENS: bool = true;

    fn hold<T>(open: impl FnOnce() -> T) -> Option<T> {
        Some(open())
    }

    fn work_span(work: &Work<'_>) -> String {
        match work {
            Work::Statement { info, .. } => info.operation.as_str().to_owned(),
            Work::Connection(_) => "connect".to_owned(),
            Work::Checkout(_) => "checkout".to_owned(),
            Work::MigrationRun(run) => format!("run {}", run.command.as_str()),
            Work::Migration(info) => format!("migration {}", info.version),
            Work::SchemaChange(change) => change.kind().as_str().to_owned(),
        }
    }

    fn transaction_span(_dialect: DialectId, depth: u32) -> String {
        format!("tx {depth}")
    }

    fn within<T>(span: &String, run: impl FnOnce() -> T) -> T {
        RECORDED.with_borrow_mut(|recorded| recorded.entered.push(span.clone()));

        let _entered = Entered;

        run()
    }

    fn record(span: &String, _event: &Event<'_>) {
        RECORDED.with_borrow_mut(|recorded| recorded.ended.push(span.clone()));
    }

    fn write(level: Level, target: &'static str, event: &Event<'_>) {
        let elapsed = match event {
            Event::Statement { elapsed, .. }
            | Event::Transaction { elapsed, .. }
            | Event::Connection { elapsed, .. }
            | Event::Checkout { elapsed, .. }
            | Event::MigrationRun { elapsed, .. }
            | Event::Migration { elapsed, .. }
            | Event::SchemaChange { elapsed, .. } => Some(elapsed),
            Event::FetchFailed { .. } => None,
        };
        let text = match elapsed {
            Some(elapsed) => event.to_string().replace(&format!("{elapsed:?}"), "<time>"),
            None => event.to_string(),
        };

        RECORDED.with_borrow_mut(|recorded| {
            let spans = recorded.entered.clone();

            recorded.written.push(Written {
                level,
                target,
                text,
                spans,
            });
        });
    }
}
