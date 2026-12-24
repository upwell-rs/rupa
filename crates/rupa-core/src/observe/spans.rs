//! [`Spans`]: observations as `tracing` spans and events.
//!
//! Statement and transaction spans are `DEBUG`. Every event repeats what its
//! span holds, so a subscriber that only takes warnings still learns which
//! statement it was.

use tracing::dispatcher::has_been_set;
use tracing::field::{Empty, debug};
use tracing::{Span, debug_span};

use super::event::{Event, Level, STATEMENT_TARGET, StatementEnd, TRANSACTION_TARGET};
use super::signals::Signals;
use super::{SqlText, StatementInfo};
use crate::dialect::DialectId;

/// Reports to `tracing`.
pub(super) struct Spans;

impl Signals for Spans {
    type Held<T> = Option<T>;
    type Span = Span;

    fn hold<T>(open: impl FnOnce() -> T) -> Option<T> {
        Some(open())
    }

    fn statement_span(info: &StatementInfo<'_>) -> Span {
        if !has_been_set() {
            return Span::none();
        }

        debug_span!(
            target: STATEMENT_TARGET,
            "statement",
            db.system.name = info.dialect.as_str(),
            db.operation.name = info.operation.as_str(),
            db.query.text = fixed(info.sql),
            outcome = Empty,
            error.type = Empty,
        )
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
        )
    }

    fn within<T>(span: &Span, run: impl FnOnce() -> T) -> T {
        span.in_scope(run)
    }

    fn record(span: &Span, event: &Event<'_>) {
        match event {
            Event::Statement { end, .. } => {
                span.record("outcome", outcome(*end));

                if let StatementEnd::Failed(kind) = end {
                    span.record("error.type", debug(kind));
                }
            }
            Event::Transaction { end, .. } => {
                span.record("outcome", end.as_str());
            }
        }
    }

    fn write(level: Level, _target: &'static str, event: &Event<'_>) {
        match event {
            Event::Statement {
                info,
                end,
                elapsed,
                slow,
            } => {
                let kind = match end {
                    StatementEnd::Failed(kind) => Some(debug(kind)),
                    StatementEnd::Succeeded | StatementEnd::Cancelled => None,
                };

                macro_rules! statement {
                    ($at:ident) => {
                        tracing::$at!(
                            target: STATEMENT_TARGET,
                            {
                                db.system.name = info.dialect.as_str(),
                                db.operation.name = info.operation.as_str(),
                                db.query.text = fixed(info.sql),
                                outcome = outcome(*end),
                                error.type = kind,
                                elapsed_seconds = elapsed.as_secs_f64(),
                                slow = *slow,
                            },
                            "{event}"
                        )
                    };
                }

                match level {
                    Level::Debug => statement!(debug),
                    Level::Warn => statement!(warn),
                }
            }
            Event::Transaction {
                dialect,
                depth,
                end,
                elapsed,
            } => tracing::debug!(
                target: TRANSACTION_TARGET,
                {
                    db.system.name = dialect.as_str(),
                    depth = *depth,
                    outcome = end.as_str(),
                    elapsed_seconds = elapsed.as_secs_f64(),
                },
                "{event}"
            ),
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

/// How a statement ended, as the `outcome` field spells it.
const fn outcome(end: StatementEnd) -> &'static str {
    match end {
        StatementEnd::Succeeded => "succeeded",
        StatementEnd::Failed(_) => "failed",
        StatementEnd::Cancelled => "cancelled",
    }
}

#[cfg(all(test, feature = "sync", feature = "async"))]
mod tests;
