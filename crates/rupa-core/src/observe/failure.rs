//! [`Failure`]: what is reported about an error.

use crate::error::ErrorKind;
use crate::exec::ExecError;

/// An error that ends observed work. Only its kind is reported, since its
/// message may quote data.
pub trait Failure {
    /// The kind that is reported.
    fn failure_kind(&self) -> ErrorKind;
}

impl<E: ExecError> Failure for E {
    fn failure_kind(&self) -> ErrorKind {
        self.kind()
    }
}
