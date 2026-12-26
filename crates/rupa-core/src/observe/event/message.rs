//! The text of an [`Event`].

use std::fmt;
use std::time::Duration;

use super::{End, Event, TransactionEnd};
use crate::observe::{MigrationInfo, MigrationRun, SqlText};

impl fmt::Display for Event<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Statement {
                info,
                end,
                elapsed,
                slow,
            } => {
                let (operation, dialect) = (info.operation.as_str(), info.dialect.as_str());

                if slow {
                    f.write_str("slow ")?;
                }

                write!(f, "{operation} on {dialect} {}", Ended(end, elapsed))?;

                text(f, info.sql)
            }
            Self::FetchFailed { info, kind } => {
                let (operation, dialect) = (info.operation.as_str(), info.dialect.as_str());

                write!(
                    f,
                    "reading more rows of {operation} on {dialect} failed ({kind:?})"
                )?;

                text(f, info.sql)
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

                write!(f, " on {} ", dialect.as_str())?;

                match end {
                    TransactionEnd::Failed { step, kind } => {
                        write!(
                            f,
                            "failed to {} after {elapsed:?} ({kind:?})",
                            step.as_str()
                        )
                    }
                    end => write!(f, "{} after {elapsed:?}", end.as_str()),
                }
            }
            Self::Connection {
                dialect,
                end,
                elapsed,
            } => write!(
                f,
                "connecting to {} {}",
                dialect.as_str(),
                Ended(end, elapsed)
            ),
            Self::Checkout {
                dialect,
                end,
                elapsed,
            } => write!(
                f,
                "waiting for a connection to {} {}",
                dialect.as_str(),
                Ended(end, elapsed)
            ),
            Self::MigrationRun { run, end, elapsed } => {
                write!(f, "{run} {}", Ended(end, elapsed))
            }
            Self::Migration { info, end, elapsed } => {
                write!(f, "{info} {}", Ended(end, elapsed))
            }
            Self::SchemaChange {
                change,
                end,
                elapsed,
            } => write!(
                f,
                "{} on {} {}",
                change.kind().as_str(),
                change.dialect().as_str(),
                Ended(end, elapsed)
            ),
        }
    }
}

/// Writes a statement's text after what is said about it, if it may be
/// reported.
fn text(f: &mut fmt::Formatter<'_>, sql: SqlText<'_>) -> fmt::Result {
    match sql.fixed() {
        Some(sql) => write!(f, ": {sql}"),
        None => Ok(()),
    }
}

/// How a call ended, and after how long.
struct Ended(End, Duration);

impl fmt::Display for Ended {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self(end, elapsed) = self;

        match end {
            End::Succeeded => write!(f, "took {elapsed:?}"),
            End::Failed(kind) => write!(f, "failed after {elapsed:?} ({kind:?})"),
            End::Cancelled => write!(f, "cancelled after {elapsed:?}"),
        }
    }
}

impl fmt::Display for MigrationRun<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "migration run {}", self.command.as_str())?;

        if let Some(stream) = self.stream {
            write!(f, " of {stream}")?;
        }

        write!(f, " on {}", self.dialect.as_str())
    }
}

impl fmt::Display for MigrationInfo<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} of migration {} of {} on {}",
            self.direction.as_str(),
            self.version,
            self.stream,
            self.dialect.as_str()
        )
    }
}
