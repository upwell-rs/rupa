//! [`Work`]: what a call does.

use std::time::Duration;

use super::{MigrationInfo, MigrationRun, SchemaChange};
use crate::dialect::DialectId;
use crate::observe::event::{End, Event};
use crate::observe::{Slow, StatementInfo};

/// What a call does that is observed from its start to its end. Its `now`
/// (sync) and `awaited` (async) run the call and report it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Work<'a> {
    /// It sends a statement.
    Statement {
        /// The statement.
        info: StatementInfo<'a>,
        /// From when on it counts as slow.
        slow: Slow,
    },
    /// It opens a connection to a database of this dialect. No setting of the
    /// connection is reported.
    Connection(DialectId),
    /// It checks a connection out of a pool to a database of this dialect,
    /// which may wait for one, open one or clean one. Only metrics tell how it
    /// ended, unless the wait ran out.
    Checkout(DialectId),
    /// It carries out a migration command.
    MigrationRun(MigrationRun<'a>),
    /// It applies or undoes a migration.
    Migration(MigrationInfo<'a>),
    /// It carries out a schema change of a migration.
    SchemaChange(SchemaChange),
}

impl<'a> Work<'a> {
    /// It sends a script of hand-written SQL, whose text is not reported.
    pub const fn script(dialect: DialectId, slow: Slow) -> Self {
        Self::Statement {
            info: StatementInfo::script(dialect),
            slow,
        }
    }

    /// What is reported once the work ended as `end`, after `elapsed`.
    pub(in crate::observe) fn ended(self, end: End, elapsed: Duration) -> Event<'a> {
        match self {
            Self::Statement { info, slow } => Event::Statement {
                info,
                end,
                elapsed,
                slow: slow.includes(elapsed),
            },
            Self::Connection(dialect) => Event::Connection {
                dialect,
                end,
                elapsed,
            },
            Self::Checkout(dialect) => Event::Checkout {
                dialect,
                end,
                elapsed,
            },
            Self::MigrationRun(run) => Event::MigrationRun { run, end, elapsed },
            Self::Migration(info) => Event::Migration { info, end, elapsed },
            Self::SchemaChange(change) => Event::SchemaChange {
                change,
                end,
                elapsed,
            },
        }
    }
}
