//! [`Fake`]: the error of the fake connections.

use crate::error::{ResultError, TxError};
use crate::exec::ExecError;

/// The fakes' error: the guards' typed errors, and a refused control
/// statement.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Fake {
    #[error(transparent)]
    Tx(#[from] TxError),
    #[error(transparent)]
    Result(#[from] ResultError),
    #[error("refused")]
    Refused,
}

impl ExecError for Fake {
    fn result_error(&self) -> Option<&ResultError> {
        match self {
            Fake::Result(e) => Some(e),
            Fake::Tx(_) | Fake::Refused => None,
        }
    }
}
