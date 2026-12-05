//! Streamed results on the memory backend: [`SnapshotCursor`], shared by
//! the sync and async `Portal`.

#[cfg(feature = "async")]
use std::task::{Context, Poll};

use rupa_core::error::{ResultError, RowError, TxError};
use rupa_core::exec::Outcome;
use rupa_core::ir::Statement;
use rupa_core::query::Expect;
#[cfg(feature = "async")]
use rupa_core::row::AsyncRowCursor;
use rupa_core::row::{Row, RowCursor};
use rupa_core::tx::Reading;

use crate::{MemoryDb, MemoryError};

/// A streamed result on the memory backend. The statement is evaluated in
/// full under the table lock when the result opens, and the lock released;
/// the rows are then decoded one at a time as the caller reads.
///
/// So it does **not** bound memory use: the snapshot is the whole result.
/// Real drivers read their rows as they arrive. While it lives, the
/// database is busy: its other statements fail with `TxError::Busy`. Nothing
/// is owed when it is dropped early. Advisory-lock statements do not
/// stream.
///
/// It runs the statements loading `#[loaded]` fields beside its rows
/// (`run_beside`) on the database directly. Every other statement fails
/// while it lives, so they see the database as its own statement did,
/// without a snapshot.
///
/// It does not wait for statements that passed their busy check before it
/// opened (`Gate::wait_idle`): it holds no lock while it lives, so such a
/// statement takes the table lock before or after the snapshot, never in
/// the middle of it, and nothing waits for the cursor.
pub struct SnapshotCursor<'c> {
    db: &'c MemoryDb,
    rows: Box<dyn RowCursor<Error = RowError> + Send>,
    _reading: Reading<'c>,
}

impl SnapshotCursor<'_> {
    /// The next row of the snapshot, with a failure to read it as the
    /// backend's own error, as a portal's cursor yields it.
    fn next(&mut self) -> Option<Result<&dyn Row, MemoryError>> {
        let next = self.rows.next_row()?;

        Some(next.map_err(|e| ResultError::from(e).into()))
    }

    /// Runs `statement` on the database beside the rows; a lock statement
    /// does not stream.
    fn beside(&self, statement: &Statement) -> Result<Outcome, MemoryError> {
        self.db.locks.usable()?;

        if let Statement::Lock(_) = statement {
            return Err(TxError::Busy.into());
        }

        self.db.lock().run_statement(statement)
    }
}

impl RowCursor for SnapshotCursor<'_> {
    type Error = MemoryError;

    fn next_row(&mut self) -> Option<Result<&dyn Row, MemoryError>> {
        self.next()
    }

    fn run_beside(
        &mut self,
        statement: &Statement,
        _expect: Expect,
    ) -> Option<Result<Outcome, MemoryError>> {
        Some(self.beside(statement))
    }
}

/// Always ready: the rows are in memory.
#[cfg(feature = "async")]
impl AsyncRowCursor for SnapshotCursor<'_> {
    type Error = MemoryError;

    fn poll_next_row(
        &mut self,
        _cx: &mut Context<'_>,
    ) -> Poll<Option<Result<&dyn Row, MemoryError>>> {
        Poll::Ready(self.next())
    }

    fn poll_beside(
        &mut self,
        _cx: &mut Context<'_>,
        statement: &Statement,
        _expect: Expect,
    ) -> Poll<Option<Result<Outcome, MemoryError>>> {
        Poll::Ready(Some(self.beside(statement)))
    }
}

impl MemoryDb {
    /// Opens a streamed result of `statement`: marks the database busy and
    /// evaluates the statement into a snapshot.
    pub(crate) fn snapshot(
        &self,
        statement: &Statement,
    ) -> Result<SnapshotCursor<'_>, MemoryError> {
        self.locks.usable()?;

        let reading = self.gate.read()?;

        match self.lock().run_statement(statement)? {
            Outcome::Rows(rows) => Ok(SnapshotCursor {
                db: self,
                rows,
                _reading: reading,
            }),
            Outcome::Affected(_) => Err(ResultError::ShapeMismatch.into()),
        }
    }
}
