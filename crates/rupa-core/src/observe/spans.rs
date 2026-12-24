//! [`Spans`]: observations as `tracing` spans and events.
//!
//! Every span is `DEBUG`. Every event repeats what its span holds, so a
//! subscriber that only takes warnings still learns what it is about.

use tracing::dispatcher::has_been_set;
use tracing::field::{Empty, debug};
use tracing::{Span, debug_span};

use super::Work;
use super::event::target::{
    CONNECTION_TARGET, FETCH_TARGET, MIGRATION_TARGET, POOL_TARGET, STATEMENT_TARGET,
    TRANSACTION_TARGET,
};
use super::event::{Event, Level, TransactionStep};
use super::fields::{
    COMMAND, DB_OPERATION, DB_QUERY_TEXT, DB_SYSTEM, DEPTH, DIRECTION, ELAPSED_SECONDS, ERROR_TYPE,
    FAILED_STEP, KIND, OUTCOME, SLOW, STREAM, VERSION,
};
use super::signals::Signals;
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

    const LISTENS: bool = true;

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
                { DB_SYSTEM } = info.dialect.as_str(),
                { DB_OPERATION } = info.operation.as_str(),
                { DB_QUERY_TEXT } = info.sql.fixed(),
                { OUTCOME } = Empty,
                { ERROR_TYPE } = Empty,
            ),
            Work::Connection(dialect) => debug_span!(
                target: CONNECTION_TARGET,
                "connect",
                { DB_SYSTEM } = dialect.as_str(),
                { OUTCOME } = Empty,
                { ERROR_TYPE } = Empty,
            ),
            Work::Checkout(_) => Span::none(),
            Work::MigrationRun(run) => debug_span!(
                target: MIGRATION_TARGET,
                "migration_run",
                { DB_SYSTEM } = run.dialect.as_str(),
                { STREAM } = run.stream,
                { COMMAND } = run.command.as_str(),
                { OUTCOME } = Empty,
                { ERROR_TYPE } = Empty,
            ),
            Work::Migration(info) => debug_span!(
                target: MIGRATION_TARGET,
                "migration",
                { DB_SYSTEM } = info.dialect.as_str(),
                { STREAM } = info.stream,
                { VERSION } = %info.version,
                { DIRECTION } = info.direction.as_str(),
                { OUTCOME } = Empty,
                { ERROR_TYPE } = Empty,
            ),
            Work::SchemaChange(change) => debug_span!(
                target: MIGRATION_TARGET,
                "schema_change",
                { DB_SYSTEM } = change.dialect().as_str(),
                { KIND } = change.kind().as_str(),
                { OUTCOME } = Empty,
                { ERROR_TYPE } = Empty,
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
            { DB_SYSTEM } = dialect.as_str(),
            { DEPTH } = depth,
            { OUTCOME } = Empty,
            { FAILED_STEP } = Empty,
            { ERROR_TYPE } = Empty,
        )
    }

    fn within<T>(span: &Span, run: impl FnOnce() -> T) -> T {
        span.in_scope(run)
    }

    fn record(span: &Span, event: &Event<'_>) {
        let (outcome, kind) = match event {
            Event::Statement { end, .. }
            | Event::Connection { end, .. }
            | Event::Checkout { end, .. }
            | Event::MigrationRun { end, .. }
            | Event::Migration { end, .. }
            | Event::SchemaChange { end, .. } => (end.as_str(), end.error_type()),
            Event::Transaction { end, .. } => {
                if let Some(step) = end.failed_step() {
                    span.record(FAILED_STEP, step.as_str());
                }

                (end.as_str(), end.error_type())
            }
            Event::FetchFailed { .. } => return,
        };

        span.record(OUTCOME, outcome);

        if let Some(kind) = kind {
            span.record(ERROR_TYPE, debug(kind));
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
                { DB_SYSTEM } = info.dialect.as_str(),
                { DB_OPERATION } = info.operation.as_str(),
                { DB_QUERY_TEXT } = info.sql.fixed(),
                { OUTCOME } = end.as_str(),
                { ERROR_TYPE } = end.error_type().map(debug),
                { ELAPSED_SECONDS } = elapsed.as_secs_f64(),
                { SLOW } = *slow,
            }),
            Event::FetchFailed { info, kind } => write_event!(level, event, FETCH_TARGET, {
                { DB_SYSTEM } = info.dialect.as_str(),
                { DB_OPERATION } = info.operation.as_str(),
                { DB_QUERY_TEXT } = info.sql.fixed(),
                { OUTCOME } = "failed",
                { ERROR_TYPE } = debug(kind),
            }),
            Event::Transaction {
                dialect,
                depth,
                end,
                elapsed,
            } => write_event!(level, event, TRANSACTION_TARGET, {
                { DB_SYSTEM } = dialect.as_str(),
                { DEPTH } = *depth,
                { OUTCOME } = end.as_str(),
                { FAILED_STEP } = end.failed_step().map(TransactionStep::as_str),
                { ERROR_TYPE } = end.error_type().map(debug),
                { ELAPSED_SECONDS } = elapsed.as_secs_f64(),
            }),
            Event::Connection {
                dialect,
                end,
                elapsed,
            } => write_event!(level, event, CONNECTION_TARGET, {
                { DB_SYSTEM } = dialect.as_str(),
                { OUTCOME } = end.as_str(),
                { ERROR_TYPE } = end.error_type().map(debug),
                { ELAPSED_SECONDS } = elapsed.as_secs_f64(),
            }),
            Event::Checkout {
                dialect,
                end,
                elapsed,
            } => write_event!(level, event, POOL_TARGET, {
                { DB_SYSTEM } = dialect.as_str(),
                { OUTCOME } = end.as_str(),
                { ERROR_TYPE } = end.error_type().map(debug),
                { ELAPSED_SECONDS } = elapsed.as_secs_f64(),
            }),
            Event::MigrationRun { run, end, elapsed } => {
                write_event!(level, event, MIGRATION_TARGET, {
                    { DB_SYSTEM } = run.dialect.as_str(),
                    { STREAM } = run.stream,
                    { COMMAND } = run.command.as_str(),
                    { OUTCOME } = end.as_str(),
                    { ERROR_TYPE } = end.error_type().map(debug),
                    { ELAPSED_SECONDS } = elapsed.as_secs_f64(),
                })
            }
            Event::Migration { info, end, elapsed } => {
                write_event!(level, event, MIGRATION_TARGET, {
                    { DB_SYSTEM } = info.dialect.as_str(),
                    { STREAM } = info.stream,
                    { VERSION } = %info.version,
                    { DIRECTION } = info.direction.as_str(),
                    { OUTCOME } = end.as_str(),
                    { ERROR_TYPE } = end.error_type().map(debug),
                    { ELAPSED_SECONDS } = elapsed.as_secs_f64(),
                })
            }
            Event::SchemaChange {
                change,
                end,
                elapsed,
            } => write_event!(level, event, MIGRATION_TARGET, {
                { DB_SYSTEM } = change.dialect().as_str(),
                { KIND } = change.kind().as_str(),
                { OUTCOME } = end.as_str(),
                { ERROR_TYPE } = end.error_type().map(debug),
                { ELAPSED_SECONDS } = elapsed.as_secs_f64(),
            }),
        }
    }
}

#[cfg(all(test, feature = "sync", feature = "async"))]
mod tests;
