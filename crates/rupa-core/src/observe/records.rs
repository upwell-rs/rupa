//! [`Records`]: observations as `log` records, when `tracing` is not compiled
//! in.
//!
//! A record reads as tracing's `log` feature writes the same event: the
//! event's message, then its fields as `key=value`.

use std::fmt;
use std::time::Duration;

use super::event::{End, Event, Level, TransactionStep};
use super::fields::{
    COMMAND, DB_OPERATION, DB_QUERY_TEXT, DB_SYSTEM, DEPTH, DIRECTION, ELAPSED_SECONDS, ERROR_TYPE,
    FAILED_STEP, KIND, OUTCOME, SLOW, STREAM, VERSION,
};
use super::signals::Signals;
use super::{StatementInfo, Work};
use crate::dialect::DialectId;

/// Reports to `log`, which has no spans.
pub(super) struct Records;

impl Signals for Records {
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

    fn write(level: Level, target: &'static str, event: &Event<'_>) {
        let level = match level {
            Level::Debug => log::Level::Debug,
            Level::Warn => log::Level::Warn,
        };

        log::log!(target: target, level, "{}", Line(event));
    }
}

/// The text of an event's record. Formatted only if a logger takes it.
struct Line<'a, 'e>(&'a Event<'e>);

impl fmt::Display for Line<'_, '_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)?;

        match *self.0 {
            Event::Statement {
                info,
                end,
                elapsed,
                slow,
            } => {
                statement(f, info)?;
                ended(f, end, elapsed)?;

                field(f, SLOW, slow)
            }
            Event::FetchFailed { info, kind } => {
                statement(f, info)?;
                outcome(f, End::Failed(kind))
            }
            Event::Transaction {
                dialect,
                depth,
                end,
                elapsed,
            } => {
                field(f, DB_SYSTEM, dialect.as_str())?;
                field(f, DEPTH, depth)?;
                field(f, OUTCOME, end.as_str())?;
                optional(
                    f,
                    FAILED_STEP,
                    end.failed_step().map(TransactionStep::as_str),
                )?;
                optional(f, ERROR_TYPE, end.error_type())?;

                field(f, ELAPSED_SECONDS, elapsed.as_secs_f64())
            }
            Event::Connection {
                dialect,
                end,
                elapsed,
            }
            | Event::Checkout {
                dialect,
                end,
                elapsed,
            } => {
                field(f, DB_SYSTEM, dialect.as_str())?;
                ended(f, end, elapsed)
            }
            Event::MigrationRun { run, end, elapsed } => {
                field(f, DB_SYSTEM, run.dialect.as_str())?;
                optional(f, STREAM, run.stream)?;
                field(f, COMMAND, run.command.as_str())?;

                ended(f, end, elapsed)
            }
            Event::Migration { info, end, elapsed } => {
                field(f, DB_SYSTEM, info.dialect.as_str())?;
                field(f, STREAM, info.stream)?;
                field(f, VERSION, format_args!("{}", info.version))?;
                field(f, DIRECTION, info.direction.as_str())?;

                ended(f, end, elapsed)
            }
            Event::SchemaChange {
                change,
                end,
                elapsed,
            } => {
                field(f, DB_SYSTEM, change.dialect().as_str())?;
                field(f, KIND, change.kind().as_str())?;

                ended(f, end, elapsed)
            }
        }
    }
}

/// Writes the fields that say which statement an event is about.
fn statement(f: &mut fmt::Formatter<'_>, info: StatementInfo<'_>) -> fmt::Result {
    field(f, DB_SYSTEM, info.dialect.as_str())?;
    field(f, DB_OPERATION, info.operation.as_str())?;

    optional(f, DB_QUERY_TEXT, info.sql.fixed())
}

/// Writes the fields that say how a call ended, and after how long.
fn ended(f: &mut fmt::Formatter<'_>, end: End, elapsed: Duration) -> fmt::Result {
    outcome(f, end)?;
    field(f, ELAPSED_SECONDS, elapsed.as_secs_f64())
}

/// Writes the fields that say how a call ended.
fn outcome(f: &mut fmt::Formatter<'_>, end: End) -> fmt::Result {
    field(f, OUTCOME, end.as_str())?;
    optional(f, ERROR_TYPE, end.error_type())
}

/// Writes the field `name` if it has a value.
fn optional(f: &mut fmt::Formatter<'_>, name: &str, value: Option<impl fmt::Debug>) -> fmt::Result {
    match value {
        Some(value) => field(f, name, value),
        None => Ok(()),
    }
}

/// Writes ` name=value`, with the value as its `Debug` shows it.
fn field(f: &mut fmt::Formatter<'_>, name: &str, value: impl fmt::Debug) -> fmt::Result {
    write!(f, " {name}={value:?}")
}

#[cfg(all(test, feature = "sync", feature = "async"))]
mod tests;
