//! [`Lost`]: a connection's error with its type erased, and [`Erasing`],
//! the cursor adapter that erases it.

use std::any::Any;
#[cfg(feature = "async")]
use std::task::{Context, Poll};

use crate::exec::Outcome;
use crate::ir::Statement;
use crate::query::Expect;
#[cfg(feature = "async")]
use crate::row::AsyncRowCursor;
use crate::row::Row;
#[cfg(feature = "sync")]
use crate::row::RowCursor;

/// A pooled connection's error, erased while it passes through the cell
/// that can't name its type.
pub(crate) struct Lost(Box<dyn Any + Send>);

impl Lost {
    /// Erases `error`.
    pub(crate) fn new<E: Send + 'static>(error: E) -> Self {
        Self(Box::new(error))
    }

    /// The error again, as the type it was erased from: a pool cursor only
    /// ever erases its connection's error, which is its pool's.
    pub(crate) fn restore<E: 'static>(self) -> E {
        match self.0.downcast::<E>() {
            Ok(error) => *error,
            Err(_) => panic!("a pool cursor fails with its pool's error"),
        }
    }
}

/// A connection's cursor whose errors are erased into [`Lost`].
pub(crate) struct Erasing<C>(pub(crate) C);

#[cfg(feature = "sync")]
impl<C: RowCursor<Error: Send + 'static>> RowCursor for Erasing<C> {
    type Error = Lost;

    fn next_row(&mut self) -> Option<Result<&dyn Row, Lost>> {
        Some(self.0.next_row()?.map_err(Lost::new))
    }

    fn run_beside(
        &mut self,
        statement: &Statement,
        expect: Expect,
    ) -> Option<Result<Outcome, Lost>> {
        Some(self.0.run_beside(statement, expect)?.map_err(Lost::new))
    }
}

#[cfg(feature = "async")]
impl<C: AsyncRowCursor<Error: Send + 'static>> AsyncRowCursor for Erasing<C> {
    type Error = Lost;

    fn poll_next_row(&mut self, cx: &mut Context<'_>) -> Poll<Option<Result<&dyn Row, Lost>>> {
        self.0
            .poll_next_row(cx)
            .map(|next| Some(next?.map_err(Lost::new)))
    }

    fn poll_beside(
        &mut self,
        cx: &mut Context<'_>,
        statement: &Statement,
        expect: Expect,
    ) -> Poll<Option<Result<Outcome, Lost>>> {
        self.0
            .poll_beside(cx, statement, expect)
            .map(|ran| Some(ran?.map_err(Lost::new)))
    }

    fn poll_end(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Lost>> {
        self.0.poll_end(cx).map(|ended| ended.map_err(Lost::new))
    }
}
