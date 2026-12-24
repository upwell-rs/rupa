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
    /// A pool of fake connections handed none out.
    #[cfg(all(feature = "metrics", feature = "r2d2", feature = "deadpool"))]
    #[error(transparent)]
    Pool(Box<dyn std::error::Error + Send + Sync>),
}

impl ExecError for Fake {
    fn result_error(&self) -> Option<&ResultError> {
        match self {
            Fake::Result(e) => Some(e),
            Fake::Tx(_) | Fake::Refused => None,
            #[cfg(all(feature = "metrics", feature = "r2d2", feature = "deadpool"))]
            Fake::Pool(_) => None,
        }
    }

    #[cfg(all(feature = "metrics", feature = "r2d2", feature = "deadpool"))]
    fn kind(&self) -> crate::error::ErrorKind {
        match self {
            Fake::Pool(e) => crate::pool::CheckoutError::kind_of(&**e),
            Fake::Result(e) => e.kind(),
            Fake::Tx(_) | Fake::Refused => crate::error::ErrorKind::Other,
        }
    }
}
