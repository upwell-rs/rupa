//! What applications can see of the statements and transactions rupa runs.
//!
//! Drivers wrap the call that sends a statement in `now` (sync) or `awaited`
//! (async), and `Tx` holds a [`TransactionGuard`]. Neither knows who listens:
//! `signals` is the only module that does, and everything that is said goes
//! through its `emit`, once per event.
//!
//! Without a feature that listens, an observation is zero-sized: it runs the call
//! it wraps, reads no clock and allocates nothing.
//!
//! No bound value, SQL text made at run time or database error message gets
//! here: a statement's text is a [`SqlText`], and a failure is an
//! [`ErrorKind`](crate::error::ErrorKind).
//!
//! Not public API: only rupa's drivers use it.

mod clock;
mod event;
mod running;
mod signals;
#[cfg(not(feature = "tracing"))]
mod silent;
#[cfg(feature = "tracing")]
mod spans;
mod statement;
#[cfg(all(test, feature = "sync", feature = "async"))]
mod test_support;
#[cfg(all(test, feature = "sync", feature = "async"))]
mod tests;
mod transaction;

#[cfg(feature = "async")]
pub use statement::awaited;
#[cfg(feature = "sync")]
pub use statement::now;
pub use statement::{Operation, Report, Slow, SqlText, StatementInfo};
pub use transaction::TransactionGuard;
