//! [`Error`]: any driver's error, boxed with its kind.

use std::error::Error as StdError;
use std::fmt;

use super::{ConnectError, DslError, ErrorKind, ResultError, TxError};
use crate::exec::ExecError;

/// The error repositories and erased executors return: the driver's error,
/// boxed, with its [`ErrorKind`] and its [`ResultError`] kept aside, so
/// `NotFound` and constraint violations can be checked without knowing the
/// driver.
///
/// Repository methods need not return it: they require only
/// `E: From<rupa::Error>`, so an application error can wrap it (with
/// `thiserror`, `#[from] rupa::Error`). The driver's error stays reachable
/// through [`downcast_ref`](Self::downcast_ref) and
/// [`into_inner`](Self::into_inner).
///
/// ```
/// use rupa_core::{Error, ErrorKind, ResultError};
///
/// let e = Error::from(ResultError::NotFound);
///
/// assert!(e.is_not_found());
/// assert_eq!(e.kind(), ErrorKind::NotFound);
/// ```
#[derive(Debug)]
pub struct Error {
    inner: Box<dyn StdError + Send + Sync>,
    kind: ErrorKind,
    result: Option<ResultError>,
    outcome_unknown: bool,
}

/// The former name of [`Error`].
#[deprecated(since = "0.1.0", note = "renamed to `rupa::Error`")]
pub type DynError = Error;

impl Error {
    /// Wraps a driver error.
    pub fn new<E: ExecError>(e: E) -> Self {
        let kind = e.kind();
        let result = e.result_error().cloned();
        let outcome_unknown = e.outcome_unknown();

        Self {
            inner: Box::new(e),
            kind,
            result,
            outcome_unknown,
        }
    }

    /// Wraps any error that is not an executor error (a pool timeout, a
    /// configuration problem), as [`ErrorKind::Other`].
    pub fn other(e: impl Into<Box<dyn StdError + Send + Sync>>) -> Self {
        Self {
            inner: e.into(),
            kind: ErrorKind::Other,
            result: None,
            outcome_unknown: true,
        }
    }

    /// What kind of failure this is, as the driver classified it.
    pub fn kind(&self) -> ErrorKind {
        self.kind
    }

    /// Whether a query that expects exactly one row matched none
    /// ([`ResultError::NotFound`]).
    pub fn is_not_found(&self) -> bool {
        matches!(self.result, Some(ResultError::NotFound))
    }

    /// Whether a query that expects at most one row matched more
    /// ([`ResultError::TooManyRows`]).
    pub fn is_too_many_rows(&self) -> bool {
        matches!(self.result, Some(ResultError::TooManyRows))
    }

    /// The wrapped error, e.g. to downcast to the driver's error type.
    pub fn into_inner(self) -> Box<dyn StdError + Send + Sync> {
        self.inner
    }

    /// The wrapped error, by reference.
    pub fn get_ref(&self) -> &(dyn StdError + Send + Sync + 'static) {
        &*self.inner
    }

    /// The wrapped error as `T`, if it is one.
    pub fn downcast_ref<T: StdError + 'static>(&self) -> Option<&T> {
        self.inner.downcast_ref()
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.inner.fmt(f)
    }
}

impl StdError for Error {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        Some(&*self.inner)
    }
}

impl From<ResultError> for Error {
    fn from(e: ResultError) -> Self {
        Self {
            inner: Box::new(e.clone()),
            kind: e.kind(),
            result: Some(e),
            outcome_unknown: false,
        }
    }
}

/// Raised before anything was sent, so the outcome is known.
impl From<TxError> for Error {
    fn from(e: TxError) -> Self {
        Self {
            kind: e.kind(),
            outcome_unknown: false,
            ..Self::other(e)
        }
    }
}

/// A connection that could not be opened is [`ErrorKind::Connection`]; a
/// configuration that names no driver or is invalid is
/// [`ErrorKind::Other`].
impl From<ConnectError> for Error {
    fn from(e: ConnectError) -> Self {
        let kind = match &e {
            ConnectError::Connect(_) => ErrorKind::Connection,
            _ => ErrorKind::Other,
        };

        Self {
            kind,
            ..Self::other(e)
        }
    }
}

/// Raised while rendering, before anything was sent.
impl From<DslError> for Error {
    fn from(e: DslError) -> Self {
        Self {
            outcome_unknown: false,
            ..Self::other(e)
        }
    }
}

impl ExecError for Error {
    fn result_error(&self) -> Option<&ResultError> {
        self.result.as_ref()
    }

    fn outcome_unknown(&self) -> bool {
        self.outcome_unknown
    }

    fn kind(&self) -> ErrorKind {
        self.kind
    }

    fn into_dyn_error(self) -> Error {
        self
    }
}
