//! Streaming inside a transaction: every part of a stream on a `Tx` runs in
//! the transaction's guard, so its statements are reported there.

#[cfg(feature = "async")]
mod asynchronous;
mod guarded;
#[cfg(feature = "sync")]
mod sync;
#[cfg(all(test, feature = "sync", feature = "async"))]
mod tests;

pub(crate) use guarded::Guarded;
pub use guarded::TxCursor;
