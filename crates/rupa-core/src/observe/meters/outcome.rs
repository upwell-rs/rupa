//! How work ended, without what only one failure knows: the labels of an end.

use crate::error::ErrorKind;
use crate::observe::TransactionStep;
use crate::observe::event::{End, TransactionEnd};

/// How a call ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Outcome {
    /// It returned without an error.
    Succeeded,
    /// It returned an error.
    Failed,
    /// It was dropped before it returned.
    Cancelled,
}

impl Outcome {
    /// The outcome as events spell it.
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Succeeded => End::Succeeded.as_str(),
            Self::Failed => End::Failed(ErrorKind::Other).as_str(),
            Self::Cancelled => End::Cancelled.as_str(),
        }
    }
}

impl From<End> for Outcome {
    fn from(end: End) -> Self {
        match end {
            End::Succeeded => Self::Succeeded,
            End::Failed(_) => Self::Failed,
            End::Cancelled => Self::Cancelled,
        }
    }
}

/// How a transaction or savepoint ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TransactionOutcome {
    /// It was committed or released.
    Committed,
    /// It was rolled back.
    RolledBack,
    /// It was dropped while open.
    Dropped,
    /// Opening it failed.
    BeginFailed,
    /// Committing or releasing it failed.
    CommitFailed,
    /// Rolling it back failed.
    RollbackFailed,
}

impl TransactionOutcome {
    /// The outcome as events spell it.
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Committed => TransactionEnd::Committed.as_str(),
            Self::RolledBack => TransactionEnd::RolledBack.as_str(),
            Self::Dropped => TransactionEnd::Dropped.as_str(),
            Self::BeginFailed | Self::CommitFailed | Self::RollbackFailed => {
                Outcome::Failed.as_str()
            }
        }
    }

    /// The step that failed as events spell it, or `none`.
    pub(super) const fn failed_step(self) -> &'static str {
        match self {
            Self::Committed | Self::RolledBack | Self::Dropped => "none",
            Self::BeginFailed => TransactionStep::Begin.as_str(),
            Self::CommitFailed => TransactionStep::Commit.as_str(),
            Self::RollbackFailed => TransactionStep::Rollback.as_str(),
        }
    }
}

impl From<TransactionEnd> for TransactionOutcome {
    fn from(end: TransactionEnd) -> Self {
        match end {
            TransactionEnd::Committed => Self::Committed,
            TransactionEnd::RolledBack => Self::RolledBack,
            TransactionEnd::Dropped => Self::Dropped,
            TransactionEnd::Failed { step, .. } => match step {
                TransactionStep::Begin => Self::BeginFailed,
                TransactionStep::Commit => Self::CommitFailed,
                TransactionStep::Rollback => Self::RollbackFailed,
            },
        }
    }
}

/// Whether a transaction is one of its own or nested in another. The nesting
/// has no bound, so it is no label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TransactionKind {
    /// A transaction.
    Transaction,
    /// A savepoint in a transaction.
    Savepoint,
}

impl TransactionKind {
    /// The kind of a transaction at `depth`.
    pub(super) const fn at(depth: u32) -> Self {
        match depth {
            0 => Self::Transaction,
            _ => Self::Savepoint,
        }
    }

    /// The kind as the label spells it.
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Transaction => "transaction",
            Self::Savepoint => "savepoint",
        }
    }
}
