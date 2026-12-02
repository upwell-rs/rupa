//! The busy contract of streamed results on a client that pipelines:
//! [`Gate`].

use std::future::poll_fn;
use std::sync::atomic::{AtomicUsize, Ordering, fence};
use std::task::{Context, Poll};

use futures_util::task::AtomicWaker;
use rupa_core::TxError;
use rupa_core::tx::{ReadSlot, Reading};

/// Whether a streamed result is reading on a [`PgExecutor`], and how many
/// statements are running on it.
///
/// `tokio_postgres` pipelines the statements of concurrent tasks without a
/// lock, so the executor has none to run [`ReadSlot::check`] under. The
/// gate stands in for it as a lock statements share and a stream holds
/// alone: a statement counts itself [`running`](Self::statement) and then
/// checks the slot; a stream [`enter`s](Self::read) the slot, then
/// [waits](Self::idle) until no statement runs before it sends anything. A
/// statement that passed its check therefore finishes before the stream's
/// first message, and one that comes later sees the connection busy and
/// fails at once, without waiting.
///
/// Each side writes its own atomic, then reads the other's, with a
/// sequentially consistent fence in between, so at least one of them sees
/// the other's write.
///
/// [`PgExecutor`]: crate::PgExecutor
#[derive(Debug, Default)]
pub(crate) struct Gate {
    reading: ReadSlot,
    running: AtomicUsize,
    idle: AtomicWaker,
}

impl Gate {
    /// Counts a statement running until the guard is dropped;
    /// `Err(TxError::Busy)` while a streamed result is open.
    pub(crate) fn statement(&self) -> Result<Running<'_>, TxError> {
        self.running.fetch_add(1, Ordering::Relaxed);

        let running = Running(self);

        fence(Ordering::SeqCst);
        self.reading.check()?;

        Ok(running)
    }

    /// Marks a streamed result open until the guard is dropped;
    /// `Err(TxError::Busy)` if one is open already.
    pub(crate) fn read(&self) -> Result<Reading<'_>, TxError> {
        let reading = self.reading.enter()?;

        fence(Ordering::SeqCst);

        Ok(reading)
    }

    /// Resolves once no statement that passed its check is still running.
    pub(crate) async fn idle(&self) {
        poll_fn(|cx| self.poll_idle(cx)).await;
    }

    /// Whether a streamed result is open.
    pub(crate) fn is_reading(&self) -> bool {
        self.reading.is_reading()
    }

    /// Fenced again, since the stream may be polled on another thread than
    /// the one that entered the slot.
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
}

/// A statement running on a [`Gate`], from [`Gate::statement`].
#[must_use = "the statement counts as running only while the guard lives"]
#[derive(Debug)]
pub(crate) struct Running<'g>(&'g Gate);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        if self.0.running.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.0.idle.wake();
        }
    }
}
