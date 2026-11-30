//! [`CheckoutError`]: why a pool handed out no connection.

use std::error::Error as StdError;
use std::fmt;

use crate::error::{ConnectionKind, ErrorKind, TimeoutKind};

/// A pool could not hand out a connection: the wait ran out, or the pool is
/// closed. The drivers' `Pool` error variants box it, so their
/// [`ExecError::kind`](crate::exec::ExecError::kind) can tell a
/// [`TimeoutKind::Pool`] from a closed pool. It displays as the pool's own
/// error.
#[derive(Debug)]
pub struct CheckoutError {
    kind: ErrorKind,
    source: Box<dyn StdError + Send + Sync>,
}

impl CheckoutError {
    /// No connection became free before the pool's wait ran out.
    pub fn timed_out(source: impl Into<Box<dyn StdError + Send + Sync>>) -> Self {
        Self {
            kind: ErrorKind::Timeout(TimeoutKind::Pool),
            source: source.into(),
        }
    }

    /// The pool was closed.
    pub fn closed(source: impl Into<Box<dyn StdError + Send + Sync>>) -> Self {
        Self {
            kind: ErrorKind::Connection(ConnectionKind::Closed),
            source: source.into(),
        }
    }

    /// The kind of `error`, the error a pool checkout failed with: this
    /// error's kind when it is a [`CheckoutError`], [`ConnectionKind::Any`]
    /// otherwise.
    pub fn kind_of(error: &(dyn StdError + Send + Sync + 'static)) -> ErrorKind {
        error
            .downcast_ref::<Self>()
            .map_or(ErrorKind::Connection(ConnectionKind::Any), |e| e.kind)
    }

    /// Whether the wait ran out or the pool is closed.
    pub fn kind(&self) -> ErrorKind {
        self.kind
    }
}

impl fmt::Display for CheckoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.source.fmt(f)
    }
}

/// Transparent: the pool's error is displayed, so its own source follows.
impl StdError for CheckoutError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        self.source.source()
    }
}
