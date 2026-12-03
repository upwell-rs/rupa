//! The busy contract of streamed results, for drivers to embed: [`Gate`].

#[cfg(feature = "async")]
use std::future::poll_fn;
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering, fence};
use std::sync::{Condvar, Mutex, PoisonError};
#[cfg(feature = "async")]
use std::task::{Context, Poll};

#[cfg(feature = "async")]
use futures_util::task::AtomicWaker;

use crate::error::TxError;

#[cfg(test)]
mod tests;

/// Whether a streamed result is reading on a connection, and how many
/// statements are running on it: the busy contract of a streamed result. While
/// a result is open, every other statement on the connection fails at once
/// with [`TxError::Busy`] instead of waiting for the result, which would
/// deadlock when the thread or task holding the result waits for that
/// statement.
///
/// - **A statement** counts itself running with
///   [`statement`](Self::statement), which then checks whether a result is
///   open, and holds the [`Running`] guard from before that check until it
///   has released the connection: while it waits for the connection's lock,
///   runs, and sends what the connection owes. Every statement path does,
///   transaction-control, lock and cleanup statements included.
/// - **A cursor** marks the connection busy with [`read`](Self::read), then
///   waits until no counted statement still runs ([`wait_idle`](Self::wait_idle)
///   blocking, [`idle`](Self::idle) async), and only then takes the
///   connection's lock and sends anything. It holds the [`Reading`] guard
///   while it lives, and never holds the connection's lock while it waits.
///
/// A statement that passed its check therefore finishes before the cursor
/// sends its first message, and one that comes later fails at once. The
/// cursor waits only for statements that passed their check, which hold no
/// result and wait for nothing the cursor holds, so they always finish: no
/// interleaving of threads or tasks deadlocks.
///
/// Each side writes its own atomic, then reads the other's, with a
/// sequentially consistent fence in between, so at least one of them sees
/// the other's write: the statement sees the result open, or the cursor
/// counts the statement. A statement's check and its count are one atomic
/// operation each, with no allocation; the last statement to finish wakes
/// the cursor only while one is open.
///
/// A cursor that copies its whole result when it opens, like the memory
/// driver's snapshot, may skip the wait: it reads nothing from the
/// connection afterwards, so a statement that passed its check cannot
/// interleave with it.
#[derive(Debug, Default)]
pub struct Gate {
    reading: AtomicBool,
    running: AtomicUsize,
    sleeping: Mutex<()>,
    woken: Condvar,
    #[cfg(feature = "async")]
    idle: AtomicWaker,
}

impl Gate {
    /// A connection with no result open and no statement running.
    pub const fn new() -> Self {
        Self {
            reading: AtomicBool::new(false),
            running: AtomicUsize::new(0),
            sleeping: Mutex::new(()),
            woken: Condvar::new(),
            #[cfg(feature = "async")]
            idle: AtomicWaker::new(),
        }
    }

    /// Counts a statement running until the guard is dropped;
    /// `Err(TxError::Busy)` while a streamed result is open. Call it before
    /// waiting for the connection, and hold the guard until the connection
    /// is released (see [`Running::hold`]).
    pub fn statement(&self) -> Result<Running<'_>, TxError> {
        self.running.fetch_add(1, Ordering::Relaxed);

        let running = Running(self);

        fence(Ordering::SeqCst);

        match self.reading.load(Ordering::Relaxed) {
            true => Err(TxError::Busy),
            false => Ok(running),
        }
    }

    /// Marks a streamed result open until the guard is dropped;
    /// `Err(TxError::Busy)` if one is open already. Wait for
    /// [`idle`](Self::idle) or [`wait_idle`](Self::wait_idle) before taking
    /// the connection.
    pub fn read(&self) -> Result<Reading<'_>, TxError> {
        self.reading
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .map_err(|_| TxError::Busy)?;

        fence(Ordering::SeqCst);

        Ok(Reading(self))
    }

    /// Blocks the thread until no statement that passed its check is still
    /// running. Call it after [`read`](Self::read), and before taking the
    /// connection's lock.
    ///
    /// Fenced again, since the cursor may wait on another thread than the
    /// one that entered.
    pub fn wait_idle(&self) {
        fence(Ordering::SeqCst);

        if self.running.load(Ordering::Acquire) == 0 {
            return;
        }

        let sleeping = self.sleeping.lock().unwrap_or_else(PoisonError::into_inner);
        let _idle = self
            .woken
            .wait_while(sleeping, |()| self.running.load(Ordering::Acquire) != 0)
            .unwrap_or_else(PoisonError::into_inner);
    }

    /// Resolves once no statement that passed its check is still running;
    /// the async [`wait_idle`](Self::wait_idle). Call it after
    /// [`read`](Self::read), and before taking the connection.
    #[cfg(feature = "async")]
    pub async fn idle(&self) {
        poll_fn(|cx| self.poll_idle(cx)).await;
    }

    /// Whether a streamed result is open.
    pub fn is_reading(&self) -> bool {
        self.reading.load(Ordering::Relaxed)
    }

    /// How many statements count themselves running, including ones about
    /// to fail with `Busy`. For diagnostics and tests.
    pub fn running(&self) -> usize {
        self.running.load(Ordering::Relaxed)
    }

    /// Fenced again, since the stream may be polled on another thread than
    /// the one that entered.
    #[cfg(feature = "async")]
    fn poll_idle(&self, cx: &mut Context<'_>) -> Poll<()> {
        fence(Ordering::SeqCst);

        if self.running.load(Ordering::Acquire) == 0 {
            return Poll::Ready(());
        }

        self.idle.register(cx.waker());

        match self.running.load(Ordering::Acquire) {
            0 => Poll::Ready(()),
            _ => Poll::Pending,
        }
    }

    /// Wakes a cursor waiting for the last statement, which just finished.
    ///
    /// Fenced like [`statement`](Self::statement): if this misses a result
    /// that opened meanwhile, that cursor's own load sees the count at zero
    /// and does not wait. Without a result open there is nobody to wake, so
    /// a statement pays no lock and no system call.
    ///
    /// The wake takes the lock the sleeper checks the count under, so it
    /// cannot slip between that check and the sleep.
    fn finished(&self) {
        fence(Ordering::SeqCst);

        if !self.reading.load(Ordering::Relaxed) {
            return;
        }

        drop(self.sleeping.lock().unwrap_or_else(PoisonError::into_inner));
        self.woken.notify_all();

        #[cfg(feature = "async")]
        self.idle.wake();
    }
}

/// A statement running on a [`Gate`], from [`Gate::statement`]: a cursor
/// that opens meanwhile waits for it.
#[must_use = "the statement counts as running only while the guard lives"]
#[derive(Debug)]
pub struct Running<'g>(&'g Gate);

impl<'g> Running<'g> {
    /// Holds `conn` (the connection's lock guard) for the statement: the
    /// connection is released first when the pair is dropped, then the
    /// statement stops counting.
    pub fn hold<C>(self, conn: C) -> Admitted<'g, C> {
        Admitted {
            conn,
            _running: self,
        }
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        if self.0.running.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.0.finished();
        }
    }
}

/// A connection a statement that passed its busy check holds, from
/// [`Running::hold`]. It dereferences to the connection.
#[derive(Debug)]
pub struct Admitted<'g, C> {
    conn: C,
    _running: Running<'g>,
}

impl<C> Deref for Admitted<'_, C> {
    type Target = C;

    fn deref(&self) -> &C {
        &self.conn
    }
}

impl<C> DerefMut for Admitted<'_, C> {
    fn deref_mut(&mut self) -> &mut C {
        &mut self.conn
    }
}

/// A streamed result reading on a connection, from [`Gate::read`]: the
/// connection is busy until it is dropped.
#[must_use = "the connection is busy only while the guard lives"]
#[derive(Debug)]
pub struct Reading<'g>(&'g Gate);

impl Drop for Reading<'_> {
    fn drop(&mut self) {
        self.0.reading.store(false, Ordering::Release);
    }
}
