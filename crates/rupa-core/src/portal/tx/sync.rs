//! Streaming on a sync [`Tx`].

use std::num::NonZeroUsize;
use std::ops::Deref;

use super::{Guarded, TxCursor};
use crate::connection::{DynConnection, DynPortal};
use crate::error::{DatabaseError, TxError};
use crate::exec::graph::Script;
use crate::exec::{ExecError, Immediate, Outcome};
use crate::ir::Statement;
use crate::portal::Parts;
use crate::prepared::Bound;
use crate::query::Expect;
use crate::row::{Row, RowCursor};
use crate::sync::{Executor, Portal, Tx, TxConnection};

impl<C: RowCursor> RowCursor for TxCursor<'_, C> {
    type Error = C::Error;

    fn next_row(&mut self) -> Option<Result<&dyn Row, C::Error>> {
        self.guard.within(|| self.cursor.next_row())
    }

    fn run_beside(
        &mut self,
        statement: &Statement,
        expect: Expect,
    ) -> Option<Result<Outcome, C::Error>> {
        self.guard
            .within(|| self.cursor.run_beside(statement, expect))
    }
}

/// A transaction streams on its connection, inside the transaction.
impl<C> Portal for Tx<C>
where
    C: Deref<Target: TxConnection + Portal> + Sync,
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
impl<C> DynConnection<Immediate> for Guarded<C>
where
    C: Deref<Target: TxConnection> + Sync,
{
    fn run_dyn<'a>(
        &'a self,
        statement: &'a Statement,
        expect: Expect,
    ) -> Result<Outcome, DatabaseError> {
        self.guard
            .within(|| self.conn.execute(statement, expect))
            .map_err(ExecError::into_error)
    }

    fn run_bound_dyn<'a>(
        &'a self,
        bound: Bound<'a>,
        expect: Expect,
    ) -> Result<Outcome, DatabaseError> {
        self.guard
            .within(|| self.conn.execute_bound(bound, expect))
            .map_err(ExecError::into_error)
    }

    fn run_script_dyn<'a>(
        &'a self,
        script: &'a mut (dyn Script + Send),
    ) -> Result<(), DatabaseError> {
        let portal = self.conn.portal().ok_or(TxError::CannotStream)?;

        self.guard.within(|| portal.run_script_dyn(script))
    }

    fn portal_dyn(&self) -> Option<&dyn DynPortal<Immediate>> {
        self.sync_portal()
    }
}

/// Streams through the portal of the transaction's connection, inside the
/// transaction.
impl<C> DynPortal<Immediate> for Guarded<C>
where
    C: Deref<Target: TxConnection> + Sync,
{
    fn cursor_dyn(
        &self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<Box<dyn RowCursor<Error = DatabaseError> + '_>, DatabaseError> {
        self.open_sync(Parts {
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
    ) -> Result<Box<dyn RowCursor<Error = DatabaseError> + '_>, DatabaseError> {
        self.open_sync(Parts {
            statement,
            expect,
            batch,
            snapshot: true,
        })
    }
}

impl<C> Guarded<C>
where
    C: Deref<Target: TxConnection> + Sync,
{
    /// What the transaction lends to stream through, if its connection
    /// streams: this, or the connection's own portal when nothing listens.
    pub(crate) fn sync_portal(&self) -> Option<&dyn DynPortal<Immediate>> {
        let portal = self.conn.portal()?;

        match self.guard.listens() {
            true => Some(self),
            false => Some(portal),
        }
    }

    /// Opens `parts`' cursor on the connection's portal.
    fn open_sync(
        &self,
        parts: Parts,
    ) -> Result<Box<dyn RowCursor<Error = DatabaseError> + '_>, DatabaseError> {
        let portal = self.conn.portal().ok_or(TxError::CannotStream)?;
        let cursor = self.guard.within(|| portal.open_dyn(parts))?;

        Ok(Box::new(TxCursor {
            cursor,
            guard: &self.guard,
        }))
    }
}
