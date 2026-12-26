//! [`Fake`]: the error of the fake connections.

use crate::error::{ErrorKind, ResultError, TxError};
use crate::exec::ExecError;
use crate::pool::CheckoutError;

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
    /// A pool of fake connections handed none out.
    #[cfg_attr(
        not(all(feature = "metrics", feature = "r2d2", feature = "deadpool")),
        allow(dead_code, reason = "only the tests of the pools' metrics make one")
    )]
    #[error(transparent)]
    Pool(Box<dyn std::error::Error + Send + Sync>),
}

impl ExecError for Fake {
    fn result_error(&self) -> Option<&ResultError> {
        match self {
            Fake::Result(e) => Some(e),
            Fake::Tx(_) | Fake::Refused | Fake::Pool(_) => None,
        }
    }

    fn kind(&self) -> ErrorKind {
        match self {
            Fake::Pool(e) => CheckoutError::kind_of(&**e),
            _ => self
                .result_error()
                .map_or(ErrorKind::Other, ResultError::kind),
        }
    }
}
