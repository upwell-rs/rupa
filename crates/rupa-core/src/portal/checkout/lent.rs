//! A streamed result behind `&dyn` that checks its connection out first:
//! [`LentCursor`], what a `SingleConnection` lends as its `DynPortal`'s
//! cursor.

use std::future::Future;
use std::task::{Context, Poll, ready};

use self_cell::self_cell;

use crate::connection::DynConnection;
use crate::error::{DatabaseError, TxError};
use crate::exec::{Awaited, BoxFuture, Outcome};
use crate::ir::Statement;
use crate::portal::Parts;
use crate::query::Expect;
use crate::row::{AsyncRowCursor, Row};

/// The erased cursor a [`Held`] reads from its connection.
type Cursor<'c> = Box<dyn AsyncRowCursor<Error = DatabaseError> + 'c>;

self_cell!(
    /// A checked-out connection, and the cursor its `DynPortal` opened on
    /// it. Dropped, it drops the cursor first, then the connection.
    struct Held {
        owner: Box<dyn DynConnection<Awaited> + Send>,

        #[covariant]
        dependent: Cursor,
    }
);

/// Where a [`LentCursor`] is.
enum State<'c> {
    /// Checking the connection out, then opening the cursor on it.
    Opening(BoxFuture<'c, Result<Held, DatabaseError>>),
    /// Reading from the connection it holds.
    Open(Held),
    /// Ended, or failed to open.
    Done,
}

/// A streamed result on a connection checked out for it, behind `&dyn`:
/// its first poll awaits the checkout, then opens the statement on the
/// connection's own portal; a failure of either is its first item. It holds
/// the connection until it is dropped.
pub(crate) struct LentCursor<'c> {
    state: State<'c>,
}

impl<'c> LentCursor<'c> {
    /// The result of `parts` on the connection `checkout` yields. A
    /// connection without a portal fails with [`TxError::CannotStream`].
    pub(crate) fn new<C>(
        checkout: impl Future<Output = Result<C, DatabaseError>> + Send + 'c,
        parts: Parts,
    ) -> Self
    where
        C: DynConnection<Awaited> + Send + 'static,
    {
        let opening = async move {
            let conn: Box<dyn DynConnection<Awaited> + Send> = Box::new(checkout.await?);

            Held::try_new(conn, |conn| {
                conn.portal_dyn()
                    .ok_or(TxError::CannotStream)?
                    .open_dyn(parts)
            })
        };

        Self {
            state: State::Opening(Box::pin(opening)),
        }
    }
}

impl LentCursor<'_> {
    /// Checks the connection out and opens the cursor on it, on the first
    /// poll.
    fn poll_open(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), DatabaseError>> {
        let State::Opening(opening) = &mut self.state else {
            return Poll::Ready(Ok(()));
        };

        match ready!(opening.as_mut().poll(cx)) {
            Ok(held) => self.state = State::Open(held),
            Err(e) => {
                self.state = State::Done;

                return Poll::Ready(Err(e));
            }
        }

        Poll::Ready(Ok(()))
    }
}

impl AsyncRowCursor for LentCursor<'_> {
    type Error = DatabaseError;

    fn poll_next_row(
        &mut self,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<&dyn Row, DatabaseError>>> {
        if let Err(e) = ready!(self.poll_open(cx)) {
            return Poll::Ready(Some(Err(e)));
        }

        let State::Open(held) = &mut self.state else {
            return Poll::Ready(None);
        };

        held.with_dependent_mut(|_, cursor| cursor.poll_next_row(cx))
    }

    fn poll_beside(
        &mut self,
        cx: &mut Context<'_>,
        statement: &Statement,
        expect: Expect,
    ) -> Poll<Option<Result<Outcome, DatabaseError>>> {
        if let Err(e) = ready!(self.poll_open(cx)) {
            return Poll::Ready(Some(Err(e)));
        }

        let State::Open(held) = &mut self.state else {
            return Poll::Ready(None);
        };

        held.with_dependent_mut(|_, cursor| cursor.poll_beside(cx, statement, expect))
    }

    fn poll_end(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), DatabaseError>> {
        let State::Open(held) = &mut self.state else {
            return Poll::Ready(Ok(()));
        };

        held.with_dependent_mut(|_, cursor| cursor.poll_end(cx))
    }
}
