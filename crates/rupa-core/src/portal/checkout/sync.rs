//! A sync pool's streamed result: [`PoolCursor`].

use std::mem;
use std::num::NonZeroUsize;

use self_cell::self_cell;

use super::{Erasing, Lost};
use crate::exec::Outcome;
use crate::ir::Statement;
use crate::portal::Parts;
use crate::portal::sync::Open;
use crate::query::Expect;
use crate::row::{Row, RowCursor};
use crate::sync::{Pool, Portal};

/// A checked-out connection that opens its cursor, with its errors erased:
/// what a [`Checked`] owns.
trait Opens: Send {
    /// [`Portal::cursor`], erased.
    fn open(&self, parts: Parts) -> Result<Cursor<'_>, Lost>;
}

impl<C: Portal + Send> Opens for C {
    fn open(&self, parts: Parts) -> Result<Cursor<'_>, Lost> {
        let cursor = Open::open(self, parts).map_err(Lost::new)?;

        Ok(Box::new(Erasing(cursor)))
    }
}

/// The erased cursor a [`Checked`] reads from its connection.
type Cursor<'c> = Box<dyn RowCursor<Error = Lost> + 'c>;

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
enum State<'p, P> {
    /// Not read yet: nothing is checked out.
    Waiting(&'p P, Parts),
    /// Reading from its own connection.
    Open(Checked),
    /// Ended, or failed to open.
    Done,
}

/// A sync pool's streamed result. Its first read checks a connection out
/// (waiting up to the pool's acquire timeout) and runs the statement on it;
/// a failure of either is its first item. It owns the connection until it
/// is dropped, so the pool's other statements run on other connections,
/// and a stream holds its pool connection until it's dropped.
pub struct PoolCursor<'p, P> {
    state: State<'p, P>,
}

impl<'p, P: Pool<Conn: Portal>> PoolCursor<'p, P> {
    /// The result of `statement` on a connection of `pool`, checked out
    /// when it is first read. What a pool's `Portal::cursor` returns; not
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

    /// Checks a connection out of `pool` and opens `parts` on it.
    fn open(pool: &P, parts: Parts) -> Result<Checked, P::Error> {
        let conn: Box<dyn Opens> = Box::new(pool.get()?);

        Checked::try_new(conn, |conn| conn.open(parts)).map_err(Lost::restore)
    }
}

impl<P: Pool<Conn: Portal>> PoolCursor<'_, P> {
    /// The checked-out connection and its cursor, checked out now if this
    /// is the first read; `None` once the result ended.
    fn checked(&mut self) -> Result<Option<&mut Checked>, P::Error> {
        self.state = match mem::replace(&mut self.state, State::Done) {
            State::Waiting(pool, parts) => State::Open(Self::open(pool, parts)?),
            state => state,
        };

        match &mut self.state {
            State::Open(checked) => Ok(Some(checked)),
            State::Waiting(..) | State::Done => Ok(None),
        }
    }
}

impl<P: Pool<Conn: Portal>> RowCursor for PoolCursor<'_, P> {
    type Error = P::Error;

    fn next_row(&mut self) -> Option<Result<&dyn Row, P::Error>> {
        let checked = match self.checked() {
            Ok(checked) => checked?,
            Err(e) => return Some(Err(e)),
        };

        checked
            .with_dependent_mut(|_, cursor| cursor.next_row())
            .map(|next| next.map_err(Lost::restore))
    }

    fn run_beside(
        &mut self,
        statement: &Statement,
        expect: Expect,
    ) -> Option<Result<Outcome, P::Error>> {
        let checked = match self.checked() {
            Ok(checked) => checked?,
            Err(e) => return Some(Err(e)),
        };

        checked
            .with_dependent_mut(|_, cursor| cursor.run_beside(statement, expect))
            .map(|ran| ran.map_err(Lost::restore))
    }
}
