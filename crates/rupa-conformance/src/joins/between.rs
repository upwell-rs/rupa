//! What the `#[loaded]` cases watch a query through: a connection that
//! runs a write of another connection between a query's statements, and a
//! pool that counts its checkouts.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use rupa::PoolStatus;
use rupa::asynchronous::{Pool, TxConnection};
use rupa::core::exec::{Awaited, BoxFuture, Engine, Outcome};
use rupa::core::ir::{Statement, TxStatement};
use rupa::core::lock::LockKey;
use rupa::core::query::{Expect, QueryResult};
use rupa::core::tx::TxSlot;

use super::*;

/// A driver's connection that runs `between`, once, after its first
/// statement, and runs queries as a driver's connection does
/// ([`run_connection`](rupa::asynchronous::run_connection)).
pub(super) struct Between<'c, C> {
    conn: &'c C,
    between: Mutex<Option<BoxFuture<'c, ()>>>,
}

impl<'c, C> Between<'c, C> {
    /// `conn`, running `between` after its first statement.
    pub(super) fn new(conn: &'c C, between: BoxFuture<'c, ()>) -> Self {
        Self {
            conn,
            between: Mutex::new(Some(between)),
        }
    }
}

impl<C: TxConnection> Engine for Between<'_, C> {
    type Mode = Awaited;
}

impl<C: TxConnection> Executor for Between<'_, C> {
    type Dialect = C::Dialect;
    type Error = C::Error;

    fn dialect(&self) -> &C::Dialect {
        self.conn.dialect()
    }

    async fn execute(&self, statement: &Statement, expect: Expect) -> Result<Outcome, C::Error> {
        let outcome = self.conn.execute(statement, expect).await?;
        let between = self.between.lock().expect("unpoisoned").take();

        if let Some(between) = between {
            between.await;
        }

        Ok(outcome)
    }

    fn run<R: QueryResult + Send>(
        &self,
        query: Query<R>,
    ) -> impl Future<Output = Result<R, C::Error>> + Send {
        rupa::asynchronous::run_connection(self, query)
    }
}

impl<C: TxConnection> TxConnection for Between<'_, C> {
    fn control(&self, statement: TxStatement) -> impl Future<Output = Result<(), C::Error>> + Send {
        self.conn.control(statement)
    }

    fn defer_rollback(&self, depth: u32) {
        self.conn.defer_rollback(depth);
    }

    fn defer_unlock(&self, key: LockKey) {
        self.conn.defer_unlock(key);
    }

    fn poison(&self) {
        self.conn.poison();
    }

    fn is_dirty(&self) -> bool {
        self.conn.is_dirty()
    }

    fn clean(&self) -> impl Future<Output = Result<(), C::Error>> + Send {
        self.conn.clean()
    }

    fn slot(&self) -> &TxSlot {
        self.conn.slot()
    }
}

/// A pool that counts its checkouts.
pub(super) struct Counting<P> {
    pool: P,
    gets: AtomicUsize,
}

impl<P> Counting<P> {
    /// `pool`, counting from none.
    pub(super) fn new(pool: P) -> Self {
        Self {
            pool,
            gets: AtomicUsize::new(0),
        }
    }

    /// The checkouts since the last call.
    pub(super) fn take_gets(&self) -> usize {
        self.gets.swap(0, Ordering::Relaxed)
    }
}

impl<P: Pool> Pool for Counting<P> {
    type Conn = P::Conn;

    fn get(&self) -> impl Future<Output = Result<P::Conn, P::Error>> + Send {
        self.gets.fetch_add(1, Ordering::Relaxed);
        self.pool.get()
    }

    fn status(&self) -> PoolStatus {
        self.pool.status()
    }
}

rupa::core::pool_executor!(@async [P: Pool] Counting<P>, |counting| counting.pool.dialect(), {});
