//! What the tests of observations share: a refusal whose message holds a
//! value, a statement to observe and a poll without a runtime.

use std::pin::Pin;
use std::task::{Context, Poll, Waker};

use super::{SqlText, StatementInfo};
use crate::dialect::DialectId;
use crate::error::{ConstraintKind, ErrorKind, ResultError};
use crate::exec::ExecError;
use crate::raw;

/// A unique violation whose message quotes the refused value, as
/// PostgreSQL's does.
#[derive(Debug, thiserror::Error)]
#[error("Key (email)=(ada@example.org) already exists")]
pub(super) struct Refused;

impl From<ResultError> for Refused {
    fn from(_: ResultError) -> Self {
        Self
    }
}

impl ExecError for Refused {
    fn result_error(&self) -> Option<&ResultError> {
        None
    }

    fn kind(&self) -> ErrorKind {
        ErrorKind::Constraint(ConstraintKind::Unique)
    }
}

/// A raw statement sent as `sql`.
pub(super) fn info(sql: SqlText<'_>) -> StatementInfo<'_> {
    let query = raw().sql("SELECT 1").rows::<i64>();

    StatementInfo::new(DialectId::Postgres, query.statement(), sql)
}

/// Polls `future` once.
pub(super) fn poll<F: Future>(future: Pin<&mut F>) -> Poll<F::Output> {
    future.poll(&mut Context::from_waker(Waker::noop()))
}
