//! Streaming executors: each mode's `Portal`, which runs a streamed query
//! ([`fetch`](crate::fetch)) while borrowing its connection, and its
//! forwarding through transactions, secured transactions and pooled
//! connections.
//!
//! A pool streams on a connection it checks out for the result (each
//! mode's `PoolCursor`, in [`checkout`]): the result owns the connection
//! until it is dropped.

#[cfg(feature = "async")]
pub(crate) mod asynchronous;
pub(crate) mod checkout;
#[cfg(feature = "sync")]
pub(crate) mod sync;

#[cfg(any(feature = "sync", feature = "async"))]
use std::num::NonZeroUsize;

#[cfg(any(feature = "sync", feature = "async"))]
use crate::error::ResultError;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::ir::Statement;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::query::{Expect, Query};

/// What a portal's cursor opens: the statement, its expected shape, the
/// batch size, and whether the cursor owns a read-only snapshot
/// (`Portal::snapshot_cursor`).
#[cfg(any(feature = "sync", feature = "async"))]
pub(crate) struct Parts {
    pub(crate) statement: Statement,
    pub(crate) expect: Expect,
    pub(crate) batch: Option<NonZeroUsize>,
    pub(crate) snapshot: bool,
}

/// The parts of `query` a portal's cursor opens with, once it is known to
/// be runnable.
#[cfg(any(feature = "sync", feature = "async"))]
pub(crate) fn parts<R, E: From<ResultError>>(query: Query<R>) -> Result<Parts, E> {
    query.ensure_runnable()?;

    Ok(Parts {
        expect: query.expect(),
        batch: query.batch(),
        snapshot: false,
        statement: query.into_statement(),
    })
}
