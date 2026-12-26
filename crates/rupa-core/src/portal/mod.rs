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
pub(crate) mod tx;

#[cfg(any(feature = "sync", feature = "async"))]
use std::num::NonZeroUsize;

#[cfg(any(feature = "sync", feature = "async"))]
use crate::dialect::DialectId;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::error::ResultError;
#[cfg(any(feature = "sync", feature = "async"))]
use crate::fetch::Plan;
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
/// be runnable, and how its rows decode. Rows that load `#[loaded]` fields
/// chunk their keys under `dialect`'s parameter limit, or under every
/// dialect's when it is unknown (`None`, behind `&dyn`).
#[cfg(any(feature = "sync", feature = "async"))]
pub(crate) fn parts<R>(
    query: Query<R>,
    dialect: Option<DialectId>,
) -> (Result<Parts, ResultError>, Plan) {
    let plan = Plan {
        batch: query.batch(),
        loads: query
            .streams()
            .map(|loads| dialect.map_or(loads, |dialect| loads.in_dialect(dialect))),
    };
    let opened = query.ensure_runnable().map(|()| Parts {
        expect: query.expect(),
        batch: plan.fetch(),
        snapshot: plan.snapshot(),
        statement: query.into_statement(),
    });

    (opened, plan)
}
