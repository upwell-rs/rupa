//! [`Event`]: what is said about a statement or transaction that ended.

use std::fmt;
use std::time::Duration;

use super::{SqlText, StatementInfo};
use crate::dialect::DialectId;
use crate::error::ErrorKind;
use crate::exec::ExecError;

/// The target of statement events.
pub(super) const STATEMENT_TARGET: &str = "rupa::statement";
/// The target of transaction events.
pub(super) const TRANSACTION_TARGET: &str = "rupa::transaction";

/// How much attention an event asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Level {
    /// Ordinary work.
    Debug,
    /// A slow or failed statement.
    Warn,
}

/// How a statement ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StatementEnd {
    /// The database answered.
    Succeeded,
    /// The call returned an error.
    Failed(ErrorKind),
    /// The call was dropped before it returned: its future was cancelled, or
    /// it panicked.
    Cancelled,
}

impl StatementEnd {
    /// How a statement that returned `result` ended.
    pub(super) fn of<T, E: ExecError>(result: &Result<T, E>) -> Self {
        match result {
            Ok(_) => Self::Succeeded,
            Err(error) => Self::Failed(error.kind()),
        }
    }
}

/// How a transaction or savepoint ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TransactionEnd {
    /// `COMMIT` or `RELEASE` succeeded.
    Committed,
    /// `ROLLBACK` succeeded.
    RolledBack,
    /// It was dropped while open, or ending it failed or was cancelled.
    Dropped,
}

impl TransactionEnd {
    /// The end as events spell it.
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Committed => "committed",
            Self::RolledBack => "rolled_back",
            Self::Dropped => "dropped",
        }
    }
}

/// Something that happened. Its text (`Display`) is safe to log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Event<'a> {
    /// A statement ended.
    Statement {
        /// The statement.
        info: StatementInfo<'a>,
        /// How it ended.
        end: StatementEnd,
        /// How long it ran.
        elapsed: Duration,
        /// Whether it reached the threshold for slow statements.
        slow: bool,
    },
    /// A transaction (`depth == 0`) or savepoint ended.
    Transaction {
        /// The database's dialect.
        dialect: DialectId,
        /// `0` for a transaction, `n` for the `n`th nested savepoint.
        depth: u32,
        /// How it ended.
        end: TransactionEnd,
        /// How long it was open.
        elapsed: Duration,
    },
}

impl Event<'_> {
    /// The level the event is emitted at.
    pub(super) const fn level(&self) -> Level {
        match self {
            Self::Statement { slow: true, .. }
            | Self::Statement {
                end: StatementEnd::Failed(_),
                ..
            } => Level::Warn,
            Self::Statement { .. } | Self::Transaction { .. } => Level::Debug,
        }
    }

    /// The target the event is emitted under.
    pub(super) const fn target(&self) -> &'static str {
        match self {
            Self::Statement { .. } => STATEMENT_TARGET,
            Self::Transaction { .. } => TRANSACTION_TARGET,
        }
    }
}

impl fmt::Display for Event<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Statement {
                info,
                end,
                elapsed,
                slow,
            } => {
                if *slow {
                    f.write_str("slow ")?;
                }

                write!(
                    f,
                    "{} on {} ",
                    info.operation.as_str(),
                    info.dialect.as_str()
                )?;

                match end {
                    StatementEnd::Succeeded => write!(f, "took {elapsed:?}")?,
                    StatementEnd::Failed(kind) => write!(f, "failed after {elapsed:?} ({kind:?})")?,
                    StatementEnd::Cancelled => write!(f, "cancelled after {elapsed:?}")?,
                }

                match info.sql {
                    SqlText::Fixed(sql) => write!(f, ": {sql}"),
                    SqlText::Runtime => Ok(()),
                }
            }
            Self::Transaction {
                dialect,
                depth,
                end,
                elapsed,
            } => {
                match depth {
                    0 => f.write_str("transaction")?,
                    depth => write!(f, "savepoint {depth}")?,
                }

                write!(
                    f,
                    " on {} {} after {elapsed:?}",
                    dialect.as_str(),
                    end.as_str()
                )
            }
        }
    }
}
