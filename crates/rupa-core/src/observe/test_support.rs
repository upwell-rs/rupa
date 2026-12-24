//! What the tests of observations share: a refusal whose message holds a
//! value, the statements and work to observe and a poll without a runtime.

use std::pin::Pin;
#[cfg(any(feature = "tracing", feature = "log", feature = "metrics"))]
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

#[cfg(any(feature = "tracing", feature = "log", feature = "metrics"))]
use super::Fetches;
use super::{
    Failure, MigrationCommand, MigrationDirection, MigrationInfo, MigrationRun, MigrationVersion,
    SchemaChange, SqlText, StatementInfo, Work,
};
use crate::dialect::DialectId;
use crate::error::{ConstraintKind, ErrorKind, ResultError, TimeoutKind};
use crate::exec::ExecError;
use crate::ir::TableRef;
use crate::raw;
use crate::schema::SchemaOp;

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

/// A pool that had no free connection in time.
#[derive(Debug)]
pub(super) struct NoneFree;

impl Failure for NoneFree {
    fn failure_kind(&self) -> ErrorKind {
        ErrorKind::Timeout(TimeoutKind::Pool)
    }
}

/// A raw statement sent as `sql`.
pub(super) fn info(sql: SqlText<'_>) -> StatementInfo<'_> {
    let query = raw().sql("SELECT 1").rows::<i64>();

    StatementInfo::new(DialectId::Postgres, query.statement(), sql)
}

/// A run of `command` on `stream`.
pub(super) fn run(dialect: DialectId, stream: Option<&str>, command: MigrationCommand) -> Work<'_> {
    Work::MigrationRun(MigrationRun::new(dialect, stream, command))
}

/// The migration `version` of the stream `app`.
pub(super) fn migration(
    dialect: DialectId,
    version: MigrationVersion,
    direction: MigrationDirection,
) -> Work<'static> {
    Work::Migration(MigrationInfo::new(dialect, "app", version, direction))
}

/// A schema change that names a table no observation may show.
pub(super) fn schema_change(dialect: DialectId) -> Work<'static> {
    let op = SchemaOp::DropTable(TableRef::new("made_at_run_time"));

    Work::SchemaChange(SchemaChange::of(dialect, &op))
}

/// Fails the later rows of a statement with a fixed text and of one with a
/// run-time text, twice each, and drops the rows of one that did not fail.
#[cfg(any(feature = "tracing", feature = "log", feature = "metrics"))]
pub(super) fn fail_later_fetches() {
    let text = Arc::from("SELECT $1");

    for sql in [SqlText::Fixed(&text), SqlText::Runtime] {
        let mut fetches = Fetches::of(info(sql), &text);

        fetches.failed(&Refused);
        fetches.failed(&Refused);
    }

    drop(Fetches::of(info(SqlText::Fixed(&text)), &text));
}

/// Polls `future` once.
pub(super) fn poll<F: Future>(future: Pin<&mut F>) -> Poll<F::Output> {
    future.poll(&mut Context::from_waker(Waker::noop()))
}
