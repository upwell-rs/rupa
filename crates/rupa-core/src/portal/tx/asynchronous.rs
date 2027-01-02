//! Streaming on an async [`Tx`].

use std::num::NonZeroUsize;
use std::ops::Deref;
use std::task::{Context, Poll};

use super::{Guarded, TxCursor};
use crate::asynchronous::{Executor, Portal, Tx, TxConnection};
use crate::connection::{DynConnection, DynPortal};
use crate::error::{DatabaseError, TxError};
use crate::exec::graph::Script;
use crate::exec::{Awaited, BoxFuture, ExecError, Outcome};
use crate::ir::Statement;
use crate::portal::Parts;
use crate::prepared::Bound;
use crate::query::Expect;
use crate::row::{AsyncRowCursor, Row};

impl<C: AsyncRowCursor> AsyncRowCursor for TxCursor<'_, C> {
    type Error = C::Error;

    fn poll_next_row(&mut self, cx: &mut Context<'_>) -> Poll<Option<Result<&dyn Row, C::Error>>> {
        self.guard.within(|| self.cursor.poll_next_row(cx))
    }

    fn poll_beside(
        &mut self,
        cx: &mut Context<'_>,
        statement: &Statement,
        expect: Expect,
    ) -> Poll<Option<Result<Outcome, C::Error>>> {
        self.guard
            .within(|| self.cursor.poll_beside(cx, statement, expect))
    }

    fn poll_end(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), C::Error>> {
        self.guard.within(|| self.cursor.poll_end(cx))
    }
}

/// A transaction streams on its connection, inside the transaction.
impl<C> Portal for Tx<C>
where
    C: Deref<Target: TxConnection + Portal> + Send + Sync,
{
    type Cursor<'c>
        = TxCursor<'c, <C::Target as Portal>::Cursor<'c>>
    where
        Self: 'c;

    fn cursor<'c>(
        &'c self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<Self::Cursor<'c>, Self::Error> {
        let Guarded { conn, guard } = self.guarded();
        let cursor = guard.within(|| conn.cursor(statement, expect, batch))?;

        Ok(TxCursor { cursor, guard })
    }
}

/// Runs statements inside the transaction.
impl<C> DynConnection<Awaited> for Guarded<C>
where
    C: Deref<Target: TxConnection> + Send + Sync,
{
    fn run_dyn<'a>(
        &'a self,
        statement: &'a Statement,
        expect: Expect,
    ) -> BoxFuture<'a, Result<Outcome, DatabaseError>> {
        Box::pin(self.guard.awaited(async move {
            self.conn
                .execute(statement, expect)
                .await
                .map_err(ExecError::into_error)
        }))
    }

    fn run_bound_dyn<'a>(
        &'a self,
        bound: Bound<'a>,
        expect: Expect,
    ) -> BoxFuture<'a, Result<Outcome, DatabaseError>> {
        Box::pin(self.guard.awaited(async move {
            self.conn
                .execute_bound(bound, expect)
                .await
                .map_err(ExecError::into_error)
        }))
    }

    fn run_script_dyn<'a>(
        &'a self,
        script: &'a mut (dyn Script + Send),
    ) -> BoxFuture<'a, Result<(), DatabaseError>> {
        Box::pin(self.guard.awaited(async move {
            let portal = self.conn.portal().ok_or(TxError::CannotStream)?;

            portal.run_script_dyn(script).await
        }))
    }

    fn portal_dyn(&self) -> Option<&dyn DynPortal<Awaited>> {
        self.async_portal()
    }
}

/// Streams through the portal of the transaction's connection, inside the
/// transaction.
impl<C> DynPortal<Awaited> for Guarded<C>
where
    C: Deref<Target: TxConnection> + Send + Sync,
{
    fn cursor_dyn(
        &self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<Box<dyn AsyncRowCursor<Error = DatabaseError> + '_>, DatabaseError> {
        self.open_async(Parts {
            statement,
            expect,
            batch,
            snapshot: false,
        })
    }

    fn snapshot_cursor_dyn(
        &self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<Box<dyn AsyncRowCursor<Error = DatabaseError> + '_>, DatabaseError> {
        self.open_async(Parts {
            statement,
            expect,
            batch,
            snapshot: true,
        })
    }
}

impl<C> Guarded<C>
where
    C: Deref<Target: TxConnection> + Send + Sync,
{
    /// What the transaction lends to stream through, if its connection
    /// streams: this, or the connection's own portal when nothing listens.
    pub(crate) fn async_portal(&self) -> Option<&dyn DynPortal<Awaited>> {
        let portal = self.conn.portal()?;

        match self.guard.listens() {
            true => Some(self),
            false => Some(portal),
        }
    }

    /// Opens `parts`' cursor on the connection's portal.
    fn open_async(
        &self,
        parts: Parts,
    ) -> Result<Box<dyn AsyncRowCursor<Error = DatabaseError> + '_>, DatabaseError> {
        let portal = self.conn.portal().ok_or(TxError::CannotStream)?;
        let cursor = self.guard.within(|| portal.open_dyn(parts))?;

        Ok(Box::new(TxCursor {
            cursor,
            guard: &self.guard,
        }))
    }
}
