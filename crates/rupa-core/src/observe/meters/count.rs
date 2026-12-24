//! [`count`]: which metrics an event changes.

use std::time::Duration;

use metrics::{Key, Label, Level, Metadata, with_recorder};

use super::key::key;
use super::names::{
    COMMAND, CONNECTION_OPEN_DURATION, DIALECT, DIRECTION, FAILED_STEP, FETCH_FAILURES, KIND,
    MIGRATION_DURATION, MIGRATION_RUN_DURATION, OPERATION, OUTCOME, POOL_ACQUIRE_DURATION,
    POOL_TIMEOUTS, SCHEMA_CHANGE_DURATION, STATEMENT_DURATION, TRANSACTION_DURATION, TRANSACTIONS,
};
use super::outcome::{Outcome, TransactionKind, TransactionOutcome};
use crate::dialect::DialectId;
use crate::observe::event::Event;
use crate::observe::{MigrationCommand, MigrationDirection, Operation, SchemaChangeKind};

/// Counts and times what `event` is about.
pub(in crate::observe) fn count(event: &Event<'_>) {
    let target = event.target();

    match *event {
        Event::Statement {
            info, end, elapsed, ..
        } => {
            let key = key!(
                STATEMENT_DURATION,
                dialect(info.dialect),
                operation(info.operation),
                outcome(end),
            );

            time(key, target, elapsed);
        }
        Event::FetchFailed { info, .. } => {
            let key = key!(
                FETCH_FAILURES,
                dialect(info.dialect),
                operation(info.operation),
            );

            add_one(key, target);
        }
        Event::Transaction {
            dialect,
            depth,
            end,
            elapsed,
        } => {
            let kind = TransactionKind::at(depth);
            let ended = key!(
                TRANSACTIONS,
                dialect(dialect),
                transaction_kind(kind),
                transaction_outcome_and_step(end),
            );
            let timed = key!(
                TRANSACTION_DURATION,
                dialect(dialect),
                transaction_kind(kind),
                transaction_outcome(end),
            );

            add_one(ended, target);
            time(timed, target, elapsed);
        }
        Event::Connection {
            dialect,
            end,
            elapsed,
        } => {
            let key = key!(CONNECTION_OPEN_DURATION, dialect(dialect), outcome(end));

            time(key, target, elapsed);
        }
        Event::Checkout {
            dialect,
            end,
            elapsed,
        } => {
            let key = key!(POOL_ACQUIRE_DURATION, dialect(dialect), outcome(end));

            time(key, target, elapsed);

            if end.is_pool_timeout() {
                add_one(key!(POOL_TIMEOUTS, dialect(dialect)), target);
            }
        }
        Event::MigrationRun { run, end, elapsed } => {
            let key = key!(
                MIGRATION_RUN_DURATION,
                dialect(run.dialect),
                command(run.command),
                outcome(end),
            );

            time(key, target, elapsed);
        }
        Event::Migration { info, end, elapsed } => {
            let key = key!(
                MIGRATION_DURATION,
                dialect(info.dialect),
                direction(info.direction),
                outcome(end),
            );

            time(key, target, elapsed);
        }
        Event::SchemaChange {
            change,
            end,
            elapsed,
        } => {
            let key = key!(
                SCHEMA_CHANGE_DURATION,
                dialect(change.dialect()),
                schema_change(change.kind()),
                outcome(end),
            );

            time(key, target, elapsed);
        }
    }
}

/// Adds one to the counter `key`.
fn add_one(key: &Key, target: &str) {
    with_recorder(|recorder| {
        recorder
            .register_counter(key, &metadata(target))
            .increment(1);
    });
}

/// Adds `elapsed` to the histogram `key`, in seconds.
fn time(key: &Key, target: &str, elapsed: Duration) {
    with_recorder(|recorder| {
        recorder
            .register_histogram(key, &metadata(target))
            .record(elapsed.as_secs_f64());
    });
}

/// What a recorder may filter on: the target of the event that was counted.
const fn metadata(target: &str) -> Metadata<'_> {
    Metadata::new(target, Level::INFO, None)
}
