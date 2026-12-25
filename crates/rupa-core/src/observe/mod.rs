//! What applications can see of the work rupa does on a database: statements,
//! transactions, connections, pools and migrations.
//!
//! [`Work`] describes a call, and its `now` (sync) or `awaited` (async) runs
//! and reports it. Drivers use the shorter `now` and `awaited` for the
//! statements they send, [`Report`] where a statement may belong to a
//! migration, and [`Fetches`] for the later rows of a stream; `Tx` holds a
//! [`TransactionGuard`]. None of them knows who listens: `signals` is the only
//! module that does, and everything that is said goes through its `report`,
//! once per event.
//!
//! Three features listen. `tracing` reports spans and events, `log` reports
//! records, and `metrics` counts and times. With `tracing` and `log`, rupa
//! emits the `tracing` event only, and tracing's own `log` feature writes it as
//! a record while no `tracing` subscriber has been set. `metrics` works beside
//! either of them or alone: `meters` sees each event once, whatever else is
//! made of it.
//!
//! Without a feature that listens, an observation is zero-sized: it runs the call
//! it wraps, reads no clock and allocates nothing.
//!
//! No bound value, SQL text made at run time, SQL text of a migration, name of
//! a schema object, connection setting or database error message gets here: a
//! statement's text is a [`SqlText`], and a failure is an
//! [`ErrorKind`](crate::error::ErrorKind).
//!
//! Not public API: only rupa's crates use it.

mod clock;
mod event;
mod failure;
#[cfg(any(feature = "tracing", feature = "log"))]
mod fields;
mod inline;
#[cfg(all(feature = "metrics", not(any(feature = "tracing", feature = "log"))))]
mod measured;
#[cfg(feature = "metrics")]
mod meters;
#[cfg(all(feature = "log", not(feature = "tracing")))]
mod records;
mod running;
mod signals;
#[cfg(not(any(feature = "tracing", feature = "log", feature = "metrics")))]
mod silent;
#[cfg(feature = "tracing")]
mod spans;
mod statement;
#[cfg(all(test, feature = "sync", feature = "async"))]
mod test_support;
#[cfg(all(test, feature = "sync", feature = "async"))]
mod tests;
mod transaction;
mod work;

pub use event::TransactionStep;
pub use failure::Failure;
#[cfg(feature = "async")]
pub use statement::awaited;
#[cfg(feature = "sync")]
pub use statement::now;
pub use statement::{Fetches, Operation, Report, Slow, SqlText, StatementInfo};
pub use transaction::TransactionGuard;
pub use work::{
    MigrationCommand, MigrationDirection, MigrationInfo, MigrationRun, MigrationVersion,
    SchemaChange, SchemaChangeKind, Work,
};
