//! [`Spans`]: observations as `tracing` spans and events.
//!
//! Every span is `DEBUG`. Every event repeats what its span holds, so a
//! subscriber that only takes warnings still learns what it is about.

use tracing::dispatcher::has_been_set;
use tracing::field::{Empty, debug};
use tracing::{Span, debug_span};

use super::event::target::{
    CONNECTION_TARGET, FETCH_TARGET, MIGRATION_TARGET, STATEMENT_TARGET, TRANSACTION_TARGET,
};
use super::event::{Event, Level, TransactionStep};
use super::signals::Signals;
use super::{SqlText, Work};
use crate::dialect::DialectId;

/// Writes `$event` at `$level`, a constant of the call site in `tracing`,
/// with the given fields.
macro_rules! write_event {
    ($level:ident, $event:ident, $target:ident, { $($fields:tt)* }) => {
        match $level {
            Level::Debug => {
                tracing::debug!(target: $target, { $($fields)* }, "{}", $event)
            }
            Level::Warn => {
                tracing::warn!(target: $target, { $($fields)* }, "{}", $event)
            }
        }
    };
}

/// Reports to `tracing`.
pub(super) struct Spans;

impl Signals for Spans {
    type Held<T> = Option<T>;
    type Span = Span;

    fn hold<T>(open: impl FnOnce() -> T) -> Option<T> {
        Some(open())
    }

    fn work_span(work: &Work<'_>) -> Span {
        if !has_been_set() {
            return Span::none();
        }

        match work {
            Work::Statement { info, .. } => debug_span!(
                target: STATEMENT_TARGET,
                "statement",
                db.system.name = info.dialect.as_str(),
                db.operation.name = info.operation.as_str(),
                db.query.text = fixed(info.sql),
                outcome = Empty,
                error.type = Empty,
            ),
            Work::Connection(dialect) => debug_span!(
                target: CONNECTION_TARGET,
                "connect",
                db.system.name = dialect.as_str(),
                outcome = Empty,
                error.type = Empty,
            ),
            Work::MigrationRun(run) => debug_span!(
                target: MIGRATION_TARGET,
                "migration_run",
                db.system.name = run.dialect.as_str(),
                stream = run.stream,
                command = run.command.as_str(),
                outcome = Empty,
                error.type = Empty,
            ),
            Work::Migration(info) => debug_span!(
                target: MIGRATION_TARGET,
                "migration",
                db.system.name = info.dialect.as_str(),
                stream = info.stream,
                version = %info.version,
                direction = info.direction.as_str(),
                outcome = Empty,
                error.type = Empty,
            ),
            Work::SchemaChange(change) => debug_span!(
                target: MIGRATION_TARGET,
                "schema_change",
                db.system.name = change.dialect().as_str(),
                kind = change.kind().as_str(),
                outcome = Empty,
                error.type = Empty,
            ),
        }
    }

    fn transaction_span(dialect: DialectId, depth: u32) -> Span {
        if !has_been_set() {
            return Span::none();
        }

        debug_span!(
            target: TRANSACTION_TARGET,
            "transaction",
            db.system.name = dialect.as_str(),
            depth,
            outcome = Empty,
            failed_step = Empty,
            error.type = Empty,
        )
    }

    fn within<T>(span: &Span, run: impl FnOnce() -> T) -> T {
        span.in_scope(run)
    }

    fn record(span: &Span, event: &Event<'_>) {
        let (outcome, kind) = match event {
            Event::Statement { end, .. }
            | Event::Connection { end, .. }
            | Event::MigrationRun { end, .. }
            | Event::Migration { end, .. }
            | Event::SchemaChange { end, .. } => (end.as_str(), end.error_type()),
            Event::Transaction { end, .. } => {
                if let Some(step) = end.failed_step() {
                    span.record("failed_step", step.as_str());
                }

                (end.as_str(), end.error_type())
            }
            Event::FetchFailed { .. } => return,
        };

        span.record("outcome", outcome);

        if let Some(kind) = kind {
            span.record("error.type", debug(kind));
        }
    }

    fn write(level: Level, _target: &'static str, event: &Event<'_>) {
        match event {
            Event::Statement {
                info,
                end,
                elapsed,
                slow,
            } => write_event!(level, event, STATEMENT_TARGET, {
                db.system.name = info.dialect.as_str(),
                db.operation.name = info.operation.as_str(),
                db.query.text = fixed(info.sql),
                outcome = end.as_str(),
                error.type = end.error_type().map(debug),
                elapsed_seconds = elapsed.as_secs_f64(),
                slow = *slow,
            }),
            Event::FetchFailed { info, kind } => write_event!(level, event, FETCH_TARGET, {
                db.system.name = info.dialect.as_str(),
                db.operation.name = info.operation.as_str(),
                db.query.text = fixed(info.sql),
                outcome = "failed",
                error.type = debug(kind),
            }),
            Event::Transaction {
                dialect,
                depth,
                end,
                elapsed,
            } => write_event!(level, event, TRANSACTION_TARGET, {
                db.system.name = dialect.as_str(),
                depth = *depth,
                outcome = end.as_str(),
                failed_step = end.failed_step().map(TransactionStep::as_str),
                error.type = end.error_type().map(debug),
                elapsed_seconds = elapsed.as_secs_f64(),
            }),
            Event::Connection {
                dialect,
                end,
                elapsed,
            } => write_event!(level, event, CONNECTION_TARGET, {
                db.system.name = dialect.as_str(),
                outcome = end.as_str(),
                error.type = end.error_type().map(debug),
                elapsed_seconds = elapsed.as_secs_f64(),
            }),
            Event::MigrationRun { run, end, elapsed } => {
                write_event!(level, event, MIGRATION_TARGET, {
                    db.system.name = run.dialect.as_str(),
                    stream = run.stream,
                    command = run.command.as_str(),
                    outcome = end.as_str(),
                    error.type = end.error_type().map(debug),
                    elapsed_seconds = elapsed.as_secs_f64(),
                })
            }
            Event::Migration { info, end, elapsed } => {
                write_event!(level, event, MIGRATION_TARGET, {
                    db.system.name = info.dialect.as_str(),
                    stream = info.stream,
                    version = %info.version,
                    direction = info.direction.as_str(),
                    outcome = end.as_str(),
                    error.type = end.error_type().map(debug),
                    elapsed_seconds = elapsed.as_secs_f64(),
                })
            }
            Event::SchemaChange {
                change,
                end,
                elapsed,
            } => write_event!(level, event, MIGRATION_TARGET, {
                db.system.name = change.dialect().as_str(),
                kind = change.kind().as_str(),
                outcome = end.as_str(),
                error.type = end.error_type().map(debug),
                elapsed_seconds = elapsed.as_secs_f64(),
            }),
        }
    }
}

/// The text of a statement, if it may be reported.
fn fixed(sql: SqlText<'_>) -> Option<&str> {
    match sql {
        SqlText::Fixed(sql) => Some(sql),
        SqlText::Runtime => None,
    }
}

#[cfg(all(test, feature = "sync", feature = "async"))]
mod tests;
