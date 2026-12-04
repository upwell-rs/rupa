//! The memory backend as an async executor.

use std::future::{Future, poll_fn};
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, Waker};
use std::thread;
use std::time::Duration;

use rupa_core::DynPortal;
use rupa_core::Entity;
use rupa_core::asynchronous::{Executor, Portal, Transactional, Tx, TxConnection};
use rupa_core::dialect::Memory;
use rupa_core::error::Shared;
use rupa_core::exec::{Awaited, Engine, Outcome};
use rupa_core::ir::{Statement, TxStatement};
use rupa_core::lock::LockKey;
use rupa_core::query::{Expect, Query, QueryResult};
use rupa_core::tx::{TxOptions, TxSlot};

use crate::{LockTable, MemoryDb, MemoryError, SnapshotCursor, Step};

/// The memory backend as an async [`Executor`]. A separate type so that each
/// backend type implements exactly one executor trait, and `.execute` is
/// never ambiguous with both traits in scope.
#[derive(Debug, Clone, Default)]
pub struct AsyncMemoryDb(MemoryDb);

impl AsyncMemoryDb {
    /// An empty database: register tables before use.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates (or empties) the table for `E`.
    pub fn register<E: Entity>(&mut self) -> &mut Self {
        self.0.register::<E>();
        self
    }

    /// Enforces the foreign keys `E` declares; see
    /// [`MemoryDb::foreign_keys`].
    pub fn foreign_keys<E: Entity>(&mut self) -> &mut Self {
        self.0.foreign_keys::<E>();
        self
    }

    /// Takes advisory locks on `table`; see [`MemoryDb::with_lock_table`].
    pub fn with_lock_table(&mut self, table: LockTable) -> &mut Self {
        self.0.with_lock_table(table);
        self
    }

    /// The sync database underneath.
    pub fn inner(&self) -> &MemoryDb {
        &self.0
    }

    /// The sync database underneath, mutably.
    pub fn inner_mut(&mut self) -> &mut MemoryDb {
        &mut self.0
    }

    /// The sync database underneath, by value.
    pub fn into_inner(self) -> MemoryDb {
        self.0
    }
}

impl From<MemoryDb> for AsyncMemoryDb {
    fn from(db: MemoryDb) -> Self {
        Self(db)
    }
}

impl MemoryDb {
    /// The same database, as an async executor.
    pub fn into_async(self) -> AsyncMemoryDb {
        AsyncMemoryDb(self)
    }
}

impl Engine for AsyncMemoryDb {
    type Mode = Awaited;
}

impl Executor for AsyncMemoryDb {
    type Dialect = Memory;
    type Error = MemoryError;

    fn dialect(&self) -> &Memory {
        &self.0.dialect
    }

    /// A query with `#[loaded]` fields runs in one read-only snapshot,
    /// outside a transaction.
    fn run<R: QueryResult + Send>(
        &self,
        query: Query<R>,
    ) -> impl Future<Output = Result<R, MemoryError>> + Send {
        rupa_core::asynchronous::run_connection(self, query)
    }

    /// A blocking advisory lock waits, without blocking the thread, while
    /// another session holds the key.
    async fn execute(
        &self,
        statement: &Statement,
        _expect: Expect,
    ) -> Result<Outcome, MemoryError> {
        let _running = self.0.gate.statement()?;

        self.0.locks.usable()?;

        let Statement::Lock(lock) = statement else {
            return self.0.lock().run_statement(statement);
        };
        let session = &self.0.session;

        let sending = self.0.locks.before(statement);
        let answer = match Step::of(lock, session) {
            Step::Ready(answer) => answer,
            Step::Wait(None) => {
                let waiter = session.waiter();

                poll_fn(|cx| waiter.poll_take(lock.key, cx)).await;

                true
            }
            Step::Wait(Some(timeout)) => {
                let timer = match Timer::start(timeout) {
                    Ok(timer) => timer,
                    // Nothing was taken: a known failure, not a poison.
                    Err(e) => return sending.after(Err(e)),
                };
                let waiter = session.waiter();

                poll_fn(|cx| {
                    if waiter.poll_take(lock.key, cx).is_ready() {
                        Poll::Ready(true)
                    } else if timer.expired(cx) {
                        Poll::Ready(false)
                    } else {
                        Poll::Pending
                    }
                })
                .await
            }
        };

        self.0.finish_lock(sending, answer)
    }

    fn portal(&self) -> Option<&dyn DynPortal<Awaited>> {
        Some(self)
    }
}

/// Streams a snapshot of the result; see [`SnapshotCursor`]. Every poll is
/// ready at once.
impl Portal for AsyncMemoryDb {
    type Cursor<'c> = SnapshotCursor<'c>;

    fn cursor<'c>(
        &'c self,
        statement: Statement,
        _expect: Expect,
        _batch: Option<NonZeroUsize>,
    ) -> Result<SnapshotCursor<'c>, MemoryError> {
        self.0.snapshot(&statement)
    }
}

/// Wakes the waiting task once a timeout has passed. The memory backend has
/// no runtime to ask for a timer, so a thread of its own sleeps instead; it
/// stops as soon as the timer is dropped (its channel disconnects).
struct Timer {
    expired: Arc<AtomicBool>,
    waker: Arc<Mutex<Option<Waker>>>,
    _stop: mpsc::Sender<()>,
}

impl Timer {
    /// Starts the timer's thread; [`MemoryError::LockTimer`] if the OS
    /// refuses one.
    fn start(timeout: Duration) -> Result<Self, MemoryError> {
        let (stop, stopped) = mpsc::channel();
        let expired = Arc::new(AtomicBool::new(false));
        let waker = Arc::new(Mutex::new(None::<Waker>));
        let (fired, woken) = (Arc::clone(&expired), Arc::clone(&waker));

        thread::Builder::new()
            .name("rupa-memory-lock-timer".into())
            .spawn(move || {
                if stopped.recv_timeout(timeout) == Err(RecvTimeoutError::Timeout) {
                    fired.store(true, Ordering::Release);

                    let waker = woken.lock().unwrap_or_else(PoisonError::into_inner).take();

                    waker.into_iter().for_each(Waker::wake);
                }
            })
            .map_err(|e| MemoryError::LockTimer(Shared::new(e)))?;

        Ok(Self {
            expired,
            waker,
            _stop: stop,
        })
    }

    /// Whether the timeout passed; if not, `cx` is woken when it does. The
    /// waker is stored before the flag is read and the thread sets the flag
    /// before taking the waker, so an expiry is never missed.
    fn expired(&self, cx: &Context<'_>) -> bool {
        let mut stored = self.waker.lock().unwrap_or_else(PoisonError::into_inner);

        if !stored.as_ref().is_some_and(|w| w.will_wake(cx.waker())) {
            *stored = Some(cx.waker().clone());
        }

        drop(stored);

        self.expired.load(Ordering::Acquire)
    }
}

/// A transaction (or, nested, a savepoint) on an [`AsyncMemoryDb`]. Rolled
/// back when dropped without `commit` (immediately: nothing to await).
pub type AsyncMemoryTx<'t> = Tx<&'t AsyncMemoryDb>;

impl TxConnection for AsyncMemoryDb {
    fn control(
        &self,
        statement: TxStatement,
    ) -> impl Future<Output = Result<(), MemoryError>> + Send {
        std::future::ready(self.0.run_control(statement))
    }

    /// Nothing can fail in memory: roll back right away.
    fn defer_rollback(&self, depth: u32) {
        self.0.control_now(rupa_core::tx::rollback_to(depth));
    }

    /// Nothing can fail in memory: release right away.
    fn defer_unlock(&self, key: LockKey) {
        self.0.session.release(key);
    }

    fn poison(&self) {
        self.0.locks.poison();
    }

    /// Only a poisoned connection needs cleaning, which fails.
    fn is_dirty(&self) -> bool {
        self.0.locks.is_poisoned()
    }

    fn owes_lock_release(&self) -> bool {
        self.0.locks.is_pending()
    }

    fn clean(&self) -> impl Future<Output = Result<(), MemoryError>> + Send {
        std::future::ready(self.0.locks.usable().map_err(MemoryError::from))
    }

    fn slot(&self) -> &TxSlot {
        &self.0.slot
    }
}

impl Transactional for AsyncMemoryDb {
    type Tx<'t> = AsyncMemoryTx<'t>;

    fn begin_with(
        &self,
        options: TxOptions,
    ) -> impl Future<Output = Result<AsyncMemoryTx<'_>, MemoryError>> + Send {
        Tx::begin(self, options)
    }
}
