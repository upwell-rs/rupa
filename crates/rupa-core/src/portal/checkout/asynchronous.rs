//! An async pool's streamed result: [`PoolCursor`].

use std::mem;
use std::num::NonZeroUsize;
use std::task::{Context, Poll};

use self_cell::self_cell;

use super::{Erasing, Lost};
use crate::asynchronous::{Pool, Portal};
use crate::exec::{BoxFuture, Outcome};
use crate::ir::Statement;
use crate::portal::Parts;
use crate::portal::asynchronous::Open;
use crate::query::Expect;
use crate::row::{AsyncRowCursor, Row};

/// A checked-out connection that opens its cursor, with its errors erased:
/// what a [`Checked`] owns.
trait Opens: Send + Sync {
    /// [`Portal::cursor`], erased.
    fn open(&self, parts: Parts) -> Result<Cursor<'_>, Lost>;
}

impl<C: Portal> Opens for C {
    fn open(&self, parts: Parts) -> Result<Cursor<'_>, Lost> {
        let cursor = Open::open(self, parts).map_err(Lost::new)?;

        Ok(Box::new(Erasing(cursor)))
    }
}

/// The erased cursor a [`Checked`] reads from its connection.
type Cursor<'c> = Box<dyn AsyncRowCursor<Error = Lost> + 'c>;

self_cell!(
    /// A connection checked out of a pool, and the cursor that reads from
    /// it. Dropped, it drops the cursor first, then returns the connection.
    struct Checked {
        owner: Box<dyn Opens>,

        #[covariant]
        dependent: Cursor,
    }
);

/// Where a [`PoolCursor`] is.
#[allow(
    clippy::large_enum_variant,
    reason = "one per stream: boxing the statement would allocate to save space it holds only until it is sent"
)]
enum State<'p, P: Pool> {
    /// Not polled yet: nothing is checked out.
    Waiting(&'p P, Parts),
    /// Waiting for a connection.
    Checking(BoxFuture<'p, Result<P::Conn, P::Error>>, Parts),
    /// Reading from its own connection.
    Open(Checked),
    /// Ended, or failed to open.
    Done,
}

/// An async pool's streamed result. Its first poll checks a connection out
/// (`pool.get().await`, up to the pool's acquire timeout), then sends the
/// statement on it; a failure of either is its first item. It owns the
/// connection until it is dropped, so the pool's other statements run on
/// other connections, and a stream holds its pool connection until it's
/// dropped.
pub struct PoolCursor<'p, P: Pool> {
    state: State<'p, P>,
}

impl<'p, P: Pool<Conn: Portal>> PoolCursor<'p, P> {
    /// The result of `statement` on a connection of `pool`, checked out
    /// when it is first polled. What a pool's `Portal::cursor` returns; not
    /// public API.
    #[doc(hidden)]
    pub fn new(
        pool: &'p P,
        statement: Statement,
        expect: Expect,
        batch: Option<NonZeroUsize>,
    ) -> Self {
        let parts = Parts {
            statement,
            expect,
            batch,
            snapshot: false,
        };

        Self {
            state: State::Waiting(pool, parts),
        }
    }

    /// The cursor, opened on the connection it checks out with
    /// `snapshot_cursor` rather than `cursor`: its statements share a
    /// read-only snapshot. Not public API.
    #[doc(hidden)]
    #[must_use]
    pub fn in_snapshot(mut self) -> Self {
        if let State::Waiting(_, parts) = &mut self.state {
            parts.snapshot = true;
        }

        self
    }

    /// Opens `parts` on the checked-out `conn`.
    fn open(conn: P::Conn, parts: Parts) -> Result<Checked, P::Error> {
        let conn: Box<dyn Opens> = Box::new(conn);

        Checked::try_new(conn, |conn| conn.open(parts)).map_err(Lost::restore)
    }

    /// Checks a connection out and opens the cursor on it, once.
    fn poll_open(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), P::Error>> {
        loop {
            self.state = match mem::replace(&mut self.state, State::Done) {
                State::Waiting(pool, parts) => State::Checking(Box::pin(pool.get()), parts),
                State::Checking(mut checking, parts) => match checking.as_mut().poll(cx) {
                    Poll::Pending => {
                        self.state = State::Checking(checking, parts);

                        return Poll::Pending;
                    }
                    Poll::Ready(conn) => State::Open(Self::open(conn?, parts)?),
                },
                state => {
                    self.state = state;

                    return Poll::Ready(Ok(()));
                }
            };
        }
    }
}

impl<P: Pool<Conn: Portal>> AsyncRowCursor for PoolCursor<'_, P> {
    type Error = P::Error;

    fn poll_next_row(&mut self, cx: &mut Context<'_>) -> Poll<Option<Result<&dyn Row, P::Error>>> {
        match self.poll_open(cx) {
            Poll::Pending => return Poll::Pending,
            Poll::Ready(Err(e)) => return Poll::Ready(Some(Err(e))),
            Poll::Ready(Ok(())) => {}
        }

        let State::Open(checked) = &mut self.state else {
            return Poll::Ready(None);
        };

        checked
            .with_dependent_mut(|_, cursor| cursor.poll_next_row(cx))
            .map(|next| Some(next?.map_err(Lost::restore)))
    }

    fn poll_beside(
        &mut self,
        cx: &mut Context<'_>,
        statement: &Statement,
        expect: Expect,
    ) -> Poll<Option<Result<Outcome, P::Error>>> {
        match self.poll_open(cx) {
            Poll::Pending => return Poll::Pending,
            Poll::Ready(Err(e)) => return Poll::Ready(Some(Err(e))),
            Poll::Ready(Ok(())) => {}
        }

        let State::Open(checked) = &mut self.state else {
            return Poll::Ready(None);
        };

        checked
            .with_dependent_mut(|_, cursor| cursor.poll_beside(cx, statement, expect))
            .map(|ran| Some(ran?.map_err(Lost::restore)))
    }

    fn poll_end(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), P::Error>> {
        let State::Open(checked) = &mut self.state else {
            return Poll::Ready(Ok(()));
        };

        checked
            .with_dependent_mut(|_, cursor| cursor.poll_end(cx))
            .map(|ended| ended.map_err(Lost::restore))
    }
}
