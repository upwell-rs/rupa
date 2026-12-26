//! How observed work ends: [`End`], and [`TransactionEnd`] for a transaction.

use crate::error::{ErrorKind, TimeoutKind};
use crate::observe::Failure;

/// How a call that did some work ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::observe) enum End {
    /// It returned without an error.
    Succeeded,
    /// It returned an error.
    Failed(ErrorKind),
    /// It was dropped before it returned: its future was cancelled, or it
    /// panicked.
    Cancelled,
}

impl End {
    /// How a call that returned `result` ended.
    pub(in crate::observe) fn of<T, E: Failure>(result: &Result<T, E>) -> Self {
        match result {
            Ok(_) => Self::Succeeded,
            Err(error) => Self::Failed(error.failure_kind()),
        }
    }

    /// The end as events spell it.
    #[cfg(any(feature = "tracing", feature = "log", feature = "metrics"))]
    pub(in crate::observe) const fn as_str(self) -> &'static str {
        match self {
            Self::Succeeded => "succeeded",
            Self::Failed(_) => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    /// Whether a pool had no connection to hand out in time.
    pub(in crate::observe) const fn is_pool_timeout(self) -> bool {
        matches!(self, Self::Failed(ErrorKind::Timeout(TimeoutKind::Pool)))
    }

    /// The kind of the failure, if it failed.
    #[cfg(any(feature = "tracing", feature = "log"))]
    pub(in crate::observe) const fn error_type(self) -> Option<ErrorKind> {
        match self {
            Self::Failed(kind) => Some(kind),
            Self::Succeeded | Self::Cancelled => None,
        }
    }
}

/// A statement that opens or ends a transaction or savepoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum TransactionStep {
    /// `BEGIN` or `SAVEPOINT`.
    Begin,
    /// `COMMIT` or `RELEASE`.
    Commit,
    /// `ROLLBACK` or `ROLLBACK TO`.
    Rollback,
}

impl TransactionStep {
    /// The step as events spell it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Begin => "begin",
            Self::Commit => "commit",
            Self::Rollback => "rollback",
        }
    }
}

/// How a transaction or savepoint ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::observe) enum TransactionEnd {
    /// `COMMIT` or `RELEASE` succeeded.
    Committed,
    /// `ROLLBACK` succeeded.
    RolledBack,
    /// It was dropped while open, or opening or ending it was cancelled.
    Dropped,
    /// Opening or ending it failed.
    Failed {
        /// What failed.
        step: TransactionStep,
        /// The kind of the failure.
        kind: ErrorKind,
    },
}

impl TransactionEnd {
    /// The end as events spell it.
    pub(in crate::observe) const fn as_str(self) -> &'static str {
        match self {
            Self::Committed => "committed",
            Self::RolledBack => "rolled_back",
            Self::Dropped => "dropped",
            Self::Failed { .. } => "failed",
        }
    }

    /// The step that failed, if one did.
    #[cfg(any(feature = "tracing", feature = "log"))]
    pub(in crate::observe) const fn failed_step(self) -> Option<TransactionStep> {
        match self {
            Self::Failed { step, .. } => Some(step),
            Self::Committed | Self::RolledBack | Self::Dropped => None,
        }
    }

    /// The kind of the failure, if it failed.
    #[cfg(any(feature = "tracing", feature = "log"))]
    pub(in crate::observe) const fn error_type(self) -> Option<ErrorKind> {
        match self {
            Self::Failed { kind, .. } => Some(kind),
            Self::Committed | Self::RolledBack | Self::Dropped => None,
        }
    }
}
