//! Streaming executors: each mode's `Portal`, which runs a streamed query
//! ([`fetch`](crate::fetch)) while borrowing its connection, and its
//! forwarding through transactions, secured transactions and pooled
//! connections.
//!
//! Pools, `Database` and the erased `BoxExecutor` do not stream: a pool's
//! result would have to own the connection it borrows from. Open a
//! transaction or check a connection out, and stream on that.

#[cfg(feature = "async")]
pub(crate) mod asynchronous;
#[cfg(feature = "sync")]
pub(crate) mod sync;

use std::num::NonZeroUsize;

use crate::error::ResultError;
use crate::ir::Statement;
use crate::query::{Expect, Query};

/// What a portal's cursor opens: the statement, its expected shape and the
/// batch size.
pub(crate) type Parts = (Statement, Expect, Option<NonZeroUsize>);

/// The parts of `query` a portal's cursor opens with, once it is known to
/// be runnable.
pub(crate) fn parts<R, E: From<ResultError>>(query: Query<R>) -> Result<Parts, E> {
    query.ensure_runnable()?;

    let (expect, batch) = (query.expect(), query.batch());

    Ok((query.into_statement(), expect, batch))
}
