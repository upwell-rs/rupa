//! [`Event`]: each kind of event, with its level and target.

use std::time::Duration;

use super::target::{
    CONNECTION_TARGET, FETCH_TARGET, MIGRATION_TARGET, STATEMENT_TARGET, TRANSACTION_TARGET,
};
use super::{End, TransactionEnd};
use crate::dialect::DialectId;
use crate::error::ErrorKind;
use crate::observe::{MigrationInfo, MigrationRun, SchemaChange, StatementInfo};

/// How much attention an event asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::observe) enum Level {
    /// Ordinary work.
    Debug,
    /// A failure, a slow statement, or a migration or connection attempt that
    /// was interrupted.
    Warn,
}

/// Something that happened. Its text (`Display`) is safe to log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::observe) enum Event<'a> {
    /// A statement ended.
    Statement {
        /// The statement.
        info: StatementInfo<'a>,
        /// How it ended.
        end: End,
        /// How long it ran.
        elapsed: Duration,
        /// Whether it reached the threshold for slow statements.
        slow: bool,
    },
    /// Reading more rows of a stream failed, after its statement succeeded.
    FetchFailed {
        /// The stream's statement.
        info: StatementInfo<'a>,
        /// The kind of the failure.
        kind: ErrorKind,
    },
    /// A transaction (`depth == 0`) or savepoint ended.
    Transaction {
        /// The database's dialect.
        dialect: DialectId,
        /// `0` for a transaction, `n` for the `n`th nested savepoint.
        depth: u32,
        /// How it ended.
        end: TransactionEnd,
        /// How long it took, from sending its `BEGIN` on.
        elapsed: Duration,
    },
    /// A connection was opened, or was not. A pool whose `acquire_timeout`
    /// passes drops the attempt, so that it ends as cancelled.
    Connection {
        /// The database's dialect.
        dialect: DialectId,
        /// How opening it ended.
        end: End,
        /// How long that took.
        elapsed: Duration,
    },
    /// A migration command ended.
    MigrationRun {
        /// The run.
        run: MigrationRun<'a>,
        /// How it ended.
        end: End,
        /// How long it took, with everything it sent on its own account.
        elapsed: Duration,
    },
    /// A migration ended.
    Migration {
        /// The migration.
        info: MigrationInfo<'a>,
        /// How it ended.
        end: End,
        /// How long it took.
        elapsed: Duration,
    },
    /// A schema change of a migration ended.
    SchemaChange {
        /// The change.
        change: SchemaChange,
        /// How it ended.
        end: End,
        /// How long it took.
        elapsed: Duration,
    },
}

impl Event<'_> {
    /// The level the event is emitted at.
    pub(in crate::observe) const fn level(&self) -> Level {
        match self {
            Self::Statement { slow: true, .. }
            | Self::FetchFailed { .. }
            | Self::Transaction {
                end: TransactionEnd::Failed { .. },
                ..
            }
            | Self::Connection {
                end: End::Cancelled,
                ..
            }
            | Self::MigrationRun {
                end: End::Cancelled,
                ..
            }
            | Self::Migration {
                end: End::Cancelled,
                ..
            } => Level::Warn,
            Self::Statement { end, .. }
            | Self::Connection { end, .. }
            | Self::MigrationRun { end, .. }
            | Self::Migration { end, .. }
            | Self::SchemaChange { end, .. } => match end {
                End::Failed(_) => Level::Warn,
                End::Succeeded | End::Cancelled => Level::Debug,
            },
            Self::Transaction { .. } => Level::Debug,
        }
    }

    /// The target the event is emitted under.
    pub(in crate::observe) const fn target(&self) -> &'static str {
        match self {
            Self::Statement { .. } => STATEMENT_TARGET,
            Self::FetchFailed { .. } => FETCH_TARGET,
            Self::Transaction { .. } => TRANSACTION_TARGET,
            Self::Connection { .. } => CONNECTION_TARGET,
            Self::MigrationRun { .. } | Self::Migration { .. } | Self::SchemaChange { .. } => {
                MIGRATION_TARGET
            }
        }
    }
}
