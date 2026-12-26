//! [`SingleConnection`]: one async connection as a pool.

use std::fmt;
use std::future::Future;
use std::num::NonZeroUsize;
use std::sync::Arc;

use super::Pool;
use crate::asynchronous::{Executor, PoolCursor, Portal, TxConnection};
use crate::connection::{DynConnection, DynPortal};
use crate::dialect::Dialect as _;
use crate::error::DatabaseError;
use crate::exec::graph::{self, Script};
use crate::exec::{Awaited, BoxFuture, ExecError, Outcome};
use crate::ir::Statement;
use crate::observe::Work;
use crate::pool::{PoolStatus, Pooled};
use crate::portal::Parts;
use crate::portal::checkout::lent::LentCursor;
use crate::prepared::Bound;
use crate::query::Expect;
use crate::row::AsyncRowCursor;

/// One async connection as a [`Pool`] of size one: `get` waits until
/// the previous user dropped it.
///
/// For backends where a pool makes no sense (the in-memory database), for
/// tests, or to share one connection that has no `&self` API of its own: a
/// transaction holds the connection until it ends, so nothing else runs
/// inside it.
///
/// Unlike a real pool it cannot replace its connection. Once the connection
/// is [poisoned](TxConnection::poison) (an advisory-lock
/// operation or transaction-control statement with an unknown outcome),
/// every later `get()` fails with
/// [`TxError::Poisoned`](crate::error::TxError::Poisoned): build a new
/// `SingleConnection` on a fresh connection.
///
/// It streams when its connection does, on the concrete type and behind
/// `&dyn` (a `Database::single`, a repository trait object) alike. A
/// stream holds the connection until it is dropped, as a pool's stream
/// holds its checkout, so every other statement, transaction and stream
/// waits for it, as they wait for a transaction: nothing fails with
/// `Busy`. Don't run a statement on it in the task that holds the stream
/// open; drop the stream first.
pub struct SingleConnection<E: Executor> {
    shared: Shared<E>,
    streams: bool,
}

/// The connection a [`SingleConnection`] shares: what it checks out, and
/// the [`DynPortal`] it lends when its connection streams.
struct Shared<E: Executor> {
    conn: Arc<futures_util::lock::Mutex<E>>,
    dialect: E::Dialect,
}

impl<E: Executor> SingleConnection<E>
where
    E::Dialect: Clone,
{
    /// Wraps `executor`. It streams behind `&dyn` when `executor` lends a
    /// portal ([`Executor::portal`]) now.
    pub fn new(executor: E) -> Self {
        let dialect = executor.dialect().clone();
        let streams = executor.portal().is_some();

        Self {
            shared: Shared {
                conn: Arc::new(futures_util::lock::Mutex::new(executor)),
                dialect,
            },
            streams,
        }
    }
}

impl<E: TxConnection> Shared<E> {
    /// Waits for the connection and cleans it.
    async fn get(&self) -> Result<Pooled<futures_util::lock::OwnedMutexGuard<E>>, E::Error> {
        Work::Checkout(self.dialect.id())
            .awaited(async {
                let conn = self.conn.clone().lock_owned().await;

                conn.clean().await?;

                Ok(Pooled(conn))
            })
            .await
    }
}

impl<E: Executor> fmt::Debug for SingleConnection<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SingleConnection")
            .field("dialect", &self.shared.dialect)
            .finish_non_exhaustive()
    }
}

crate::pool_executor!(
    @async
    [E: TxConnection + Sync + 'static]
    SingleConnection<E>,
    |pool| &pool.shared.dialect,
    {
        fn portal(&self) -> Option<&dyn DynPortal<Awaited>> {
            if self.streams {
                Some(&self.shared)
            } else {
                None
            }
        }
    }
);

impl<E> Pool for SingleConnection<E>
where
    E: TxConnection + Sync + 'static,
{
    type Conn = Pooled<futures_util::lock::OwnedMutexGuard<E>>;

    fn get(&self) -> impl Future<Output = Result<Self::Conn, E::Error>> + Send {
        self.shared.get()
    }

    fn status(&self) -> PoolStatus {
        PoolStatus {
            max_size: 1,
            size: 1,
            idle: u32::from(self.shared.conn.try_lock().is_some()),
        }
    }
}

impl<E> Portal for SingleConnection<E>
where
    E: TxConnection + Portal + Sync + 'static,
{
    type Cursor<'c>
        = PoolCursor<'c, Self>
    where
        Self: 'c;

    fn cursor<'c>(
        &'c self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<Self::Cursor<'c>, E::Error> {
        Ok(PoolCursor::new(self, statement, expect, batch))
    }

    fn snapshot_cursor<'c>(
        &'c self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<Self::Cursor<'c>, E::Error> {
        Ok(PoolCursor::new(self, statement, expect, batch).in_snapshot())
    }
}

/// Runs a statement on the shared connection, waiting for it.
impl<E> DynConnection<Awaited> for Shared<E>
where
    E: TxConnection + Sync + 'static,
{
    fn run_dyn<'a>(
        &'a self,
        statement: &'a Statement,
        expect: Expect,
    ) -> BoxFuture<'a, Result<Outcome, DatabaseError>> {
        Box::pin(async move {
            let conn = self.get().await.map_err(ExecError::into_error)?;

            conn.execute(statement, expect)
                .await
                .map_err(ExecError::into_error)
        })
    }

    fn run_bound_dyn<'a>(
        &'a self,
        bound: Bound<'a>,
        expect: Expect,
    ) -> BoxFuture<'a, Result<Outcome, DatabaseError>> {
        Box::pin(async move {
            let conn = self.get().await.map_err(ExecError::into_error)?;

            conn.execute_bound(bound, expect)
                .await
                .map_err(ExecError::into_error)
        })
    }

    fn run_script_dyn<'a>(
        &'a self,
        script: &'a mut (dyn Script + Send),
    ) -> BoxFuture<'a, Result<(), DatabaseError>> {
        Box::pin(async move {
            let conn = self.get().await.map_err(ExecError::into_error)?;

            graph::asynchronous::run_atomically(script, &conn)
                .await
                .map_err(ExecError::into_error)
        })
    }

    fn portal_dyn(&self) -> Option<&dyn DynPortal<Awaited>> {
        Some(self)
    }
}

/// Streams on the shared connection's own portal: the cursor waits for the
/// connection on its first poll and holds it until it is dropped.
impl<E> DynPortal<Awaited> for Shared<E>
where
    E: TxConnection + Sync + 'static,
{
    fn cursor_dyn(
        &self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<Box<dyn AsyncRowCursor<Error = DatabaseError> + '_>, DatabaseError> {
        Ok(self.lend(Parts {
            statement,
            expect,
            batch,
            snapshot: false,
        }))
    }

    fn snapshot_cursor_dyn(
        &self,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Result<Box<dyn AsyncRowCursor<Error = DatabaseError> + '_>, DatabaseError> {
        Ok(self.lend(Parts {
            statement,
            expect,
            batch,
            snapshot: true,
        }))
    }
}

impl<E> Shared<E>
where
    E: TxConnection + Sync + 'static,
{
    /// A cursor that waits for the connection on its first poll and opens
    /// `parts` on it.
    fn lend(&self, parts: Parts) -> Box<dyn AsyncRowCursor<Error = DatabaseError> + '_> {
        let checkout = async { self.get().await.map_err(ExecError::into_error) };

        Box::new(LentCursor::new(checkout, parts))
    }
}
