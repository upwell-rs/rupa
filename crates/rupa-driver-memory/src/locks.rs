//! The in-process advisory-lock table.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use rupa_core::lock::LockKey;

/// Advisory locks shared by the databases (sessions) that hold this table.
///
/// Every [`MemoryDb`](crate::MemoryDb) starts with a table of its own; give
/// several databases the same table
/// ([`MemoryDb::with_lock_table`](crate::MemoryDb::with_lock_table)) so
/// that their locks contend, as separate processes on one PostgreSQL server
/// would. A clone of a database
/// shares its table, as another session. Locks are reentrant: a session
/// that takes a key twice releases it twice.
#[derive(Debug, Clone, Default)]
pub struct LockTable(Arc<Shared>);

/// The table's state and the waiters it wakes on each release.
#[derive(Debug, Default)]
struct Shared {
    inner: Mutex<Inner>,
    released: Condvar,
}

/// Who holds what, and the async waiters.
#[derive(Debug, Default)]
struct Inner {
    held: HashMap<LockKey, Holder>,
    wakers: Vec<Waker>,
}

/// A held key: its session and how many times that session took it.
#[derive(Debug, Clone, Copy)]
struct Holder {
    owner: u64,
    count: u32,
}

impl LockTable {
    /// An empty table.
    pub fn new() -> Self {
        Self::default()
    }

    /// The number of keys held by any session.
    pub fn held(&self) -> usize {
        self.inner().held.len()
    }

    /// The table, for one bookkeeping step. Every step leaves it consistent,
    /// so a poisoned lock is still usable.
    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.0.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Takes `key` for `owner` in the locked table; `false` if another session
/// holds it.
fn take(inner: &mut Inner, owner: u64, key: LockKey) -> bool {
    let holder = inner.held.entry(key).or_insert(Holder { owner, count: 0 });

    if holder.owner != owner {
        return false;
    }

    holder.count += 1;

    true
}

/// One session of a [`LockTable`]: a [`MemoryDb`](crate::MemoryDb)'s view of
/// it. Dropping the session releases everything it holds, as closing a
/// connection does.
#[derive(Debug)]
pub(crate) struct Session {
    table: LockTable,
    owner: u64,
}

impl Session {
    /// A new session on `table`.
    pub(crate) fn new(table: LockTable) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);

        Self {
            table,
            owner: NEXT.fetch_add(1, Ordering::Relaxed),
        }
    }

    /// The table this session is on.
    pub(crate) fn table(&self) -> &LockTable {
        &self.table
    }

    /// Takes `key` if no other session holds it.
    pub(crate) fn try_take(&self, key: LockKey) -> bool {
        take(&mut self.table.inner(), self.owner, key)
    }

    /// Takes `key`, blocking the thread while another session holds it.
    pub(crate) fn take_blocking(&self, key: LockKey) {
        let mut inner = self.table.inner();

        while !take(&mut inner, self.owner, key) {
            inner = self
                .table
                .0
                .released
                .wait(inner)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Takes `key`, blocking the thread at most `timeout` while another
    /// session holds it; `false` if it is still held then.
    pub(crate) fn take_within(&self, key: LockKey, timeout: Duration) -> bool {
        let deadline = Instant::now().checked_add(timeout);
        let mut inner = self.table.inner();

        while !take(&mut inner, self.owner, key) {
            let Some(deadline) = deadline else {
                inner = self
                    .table
                    .0
                    .released
                    .wait(inner)
                    .unwrap_or_else(PoisonError::into_inner);

                continue;
            };
            let left = deadline.saturating_duration_since(Instant::now());

            if left.is_zero() {
                return false;
            }

            inner = self
                .table
                .0
                .released
                .wait_timeout(inner, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }

        true
    }

    /// Takes `key`, or registers `cx` to be woken by the next release.
    pub(crate) fn poll_take(&self, key: LockKey, cx: &Context<'_>) -> Poll<()> {
        let mut inner = self.table.inner();

        if take(&mut inner, self.owner, key) {
            return Poll::Ready(());
        }

        inner.wakers.push(cx.waker().clone());

        Poll::Pending
    }

    /// Releases one hold of `key`; `false` if this session didn't hold it.
    pub(crate) fn release(&self, key: LockKey) -> bool {
        let mut inner = self.table.inner();
        let Some(holder) = inner.held.get_mut(&key).filter(|h| h.owner == self.owner) else {
            return false;
        };

        holder.count -= 1;

        if holder.count == 0 {
            inner.held.remove(&key);
            self.wake(inner);
        }

        true
    }

    /// Wakes every waiter; they retake the table and try again.
    fn wake(&self, mut inner: MutexGuard<'_, Inner>) {
        let wakers = std::mem::take(&mut inner.wakers);

        drop(inner);
        self.table.0.released.notify_all();
        wakers.into_iter().for_each(Waker::wake);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let mut inner = self.table.inner();
        let before = inner.held.len();

        inner.held.retain(|_, holder| holder.owner != self.owner);

        if inner.held.len() != before {
            self.wake(inner);
        }
    }
}
