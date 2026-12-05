//! A `Portal` behind `&dyn`: [`DynPortal`], what erased transactions and
//! repository trait objects stream on.

use std::num::NonZeroUsize;
#[cfg(feature = "async")]
use std::task::{Context, Poll};

#[cfg(any(feature = "sync", feature = "async"))]
use super::Connection;
use super::{DynConnection, DynMode};
#[cfg(feature = "async")]
use crate::asynchronous;
use crate::error::DatabaseError;
#[cfg(feature = "async")]
use crate::exec::Awaited;
#[cfg(feature = "sync")]
use crate::exec::Immediate;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::exec::{ExecError, Outcome};
use crate::ir::Statement;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::portal::Parts;
use crate::query::Expect;
#[cfg(feature = "async")]
use crate::row::AsyncRowCursor;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::row::Row;
#[cfg(feature = "sync")]
use crate::row::RowCursor;
#[cfg(feature = "sync")]
use crate::sync;

/// A streaming connection borrowed as a trait object, in mode `M`: every
/// `Portal` (a transaction or a checked-out connection) is one for its own
/// mode. Its cursor is boxed and fails with a [`DatabaseError`]: the one
/// allocation erasing a streamed result needs.
///
/// Executors lend theirs through `Executor::portal` (and
/// `Connection::sync_portal` / `async_portal`, `DynConnection::portal_dyn`):
/// a repository trait's streamed methods and an erased transaction
/// (`BoxTx`) stream through it, and fail with `TxError::CannotStream` on a
/// connection that has none. Async repositories need an async portal,
/// whose cursor is `Send`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` can't stream rows",
    label = "pools, transactions and checked-out connections stream, in their own mode",
    note = "`Blocking` doesn't stream; an async repository streams on an async connection"
)]
pub trait DynPortal<M: DynMode>: DynConnection<M> {
    /// The portal's `cursor`, boxed: the result of `statement`, marking the
    /// connection busy until the cursor is dropped.
    fn cursor_dyn(
        &self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<M::Cursor<'_>, DatabaseError>;

    /// The portal's `snapshot_cursor`, behind `&dyn`: a cursor whose
    /// statements beside its rows share a read-only snapshot, outside a
    /// transaction.
    fn snapshot_cursor_dyn(
        &self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<M::Cursor<'_>, DatabaseError>;
}

impl<M: DynMode> dyn DynPortal<M> + '_ {
    /// Opens `parts`' cursor, with a snapshot or without.
    #[cfg(any(feature = "sync", feature = "async"))]
    pub(crate) fn open_dyn(&self, parts: Parts) -> Result<M::Cursor<'_>, DatabaseError> {
        let Parts {
            statement,
            expect,
            batch,
            snapshot,
        } = parts;

        match snapshot {
            true => self.snapshot_cursor_dyn(statement, expect, batch),
            false => self.cursor_dyn(statement, expect, batch),
        }
    }
}

#[cfg(feature = "sync")]
impl<P> DynPortal<Immediate> for P
where
    P: sync::Portal + Connection<Mode = Immediate> + Sync + ?Sized,
{
    fn cursor_dyn(
        &self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<Box<dyn RowCursor<Error = DatabaseError> + '_>, DatabaseError> {
        let cursor = self
            .cursor(statement, expect, batch)
            .map_err(ExecError::into_error)?;

        Ok(Box::new(Erased(cursor)))
    }

    fn snapshot_cursor_dyn(
        &self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<Box<dyn RowCursor<Error = DatabaseError> + '_>, DatabaseError> {
        let cursor = self
            .snapshot_cursor(statement, expect, batch)
            .map_err(ExecError::into_error)?;

        Ok(Box::new(Erased(cursor)))
    }
}

#[cfg(feature = "async")]
impl<P> DynPortal<Awaited> for P
where
    P: asynchronous::Portal + Connection + ?Sized,
{
    fn cursor_dyn(
        &self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<Box<dyn AsyncRowCursor<Error = DatabaseError> + '_>, DatabaseError> {
        let cursor = self
            .cursor(statement, expect, batch)
            .map_err(ExecError::into_error)?;

        Ok(Box::new(Erased(cursor)))
    }

    fn snapshot_cursor_dyn(
        &self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<Box<dyn AsyncRowCursor<Error = DatabaseError> + '_>, DatabaseError> {
        let cursor = self
            .snapshot_cursor(statement, expect, batch)
            .map_err(ExecError::into_error)?;

        Ok(Box::new(Erased(cursor)))
    }
}

/// A driver's cursor whose errors are erased into [`DatabaseError`].
#[cfg(any(feature = "sync", feature = "async"))]
struct Erased<C>(C);

#[cfg(feature = "sync")]
impl<C: RowCursor<Error: ExecError>> RowCursor for Erased<C> {
    type Error = DatabaseError;

    fn next_row(&mut self) -> Option<Result<&dyn Row, DatabaseError>> {
        Some(self.0.next_row()?.map_err(ExecError::into_error))
    }

    fn run_beside(
        &mut self,
        statement: &Statement,
        expect: Expect,
    ) -> Option<Result<Outcome, DatabaseError>> {
        Some(
            self.0
                .run_beside(statement, expect)?
                .map_err(ExecError::into_error),
        )
    }
}

#[cfg(feature = "async")]
impl<C: AsyncRowCursor<Error: ExecError>> AsyncRowCursor for Erased<C> {
    type Error = DatabaseError;

    fn poll_next_row(
        &mut self,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<&dyn Row, DatabaseError>>> {
        self.0
            .poll_next_row(cx)
            .map(|next| Some(next?.map_err(ExecError::into_error)))
    }

    fn poll_beside(
        &mut self,
        cx: &mut Context<'_>,
        statement: &Statement,
        expect: Expect,
    ) -> Poll<Option<Result<Outcome, DatabaseError>>> {
        self.0
            .poll_beside(cx, statement, expect)
            .map(|ran| Some(ran?.map_err(ExecError::into_error)))
    }

    fn poll_end(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), DatabaseError>> {
        self.0
            .poll_end(cx)
            .map(|ended| ended.map_err(ExecError::into_error))
    }
}
