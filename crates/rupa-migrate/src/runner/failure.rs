//! What kind of failure a migration error is, for what is reported about it.

use std::error::Error as StdError;
use std::fmt::Debug;
use std::iter;

use rupa_core::error::{DatabaseError, ErrorKind};
use rupa_core::exec::ExecError;
use rupa_core::observe::Failure;

use crate::{Error, RunError};

impl<E: ExecError> Failure for Error<E> {
    fn failure_kind(&self) -> ErrorKind {
        match self {
            Self::Database(source) => source.kind(),
            Self::Validation(_)
            | Self::History(_)
            | Self::Blocked(_)
            | Self::MissingDown(_)
            | Self::ReservedReference(_)
            | Self::Busy
            | Self::Unmanaged
            | Self::Uncertain(_)
            | Self::Reconciled(_)
            | Self::Recovery(_)
            | Self::Adoption(_) => ErrorKind::Other,
        }
    }
}

/// The original failure's kind; cleanup failures are left out.
impl<E: ExecError, M: StdError + 'static, R: Debug> Failure for RunError<E, M, R> {
    fn failure_kind(&self) -> ErrorKind {
        match self {
            Self::Infrastructure { source, .. } => source.failure_kind(),
            Self::Migration { source, .. } => body_failure::<E>(source),
        }
    }
}

/// The kind of the driver error `E`, or of an erased one, that caused the
/// migration body's own `error`, if one did.
fn body_failure<E: ExecError>(error: &(dyn StdError + 'static)) -> ErrorKind {
    iter::successors(Some(error), |&error| error.source())
        .find_map(|error| {
            let driver = error.downcast_ref::<E>().map(ExecError::kind);

            driver.or_else(|| error.downcast_ref::<DatabaseError>().map(ExecError::kind))
        })
        .unwrap_or(ErrorKind::Other)
}

#[cfg(test)]
mod tests;
