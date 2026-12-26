//! Observing a transaction or savepoint from its opening to its end:
//! [`TransactionGuard`].

#[cfg(feature = "async")]
mod awaited;
mod guard;

#[cfg(all(test, feature = "sync", feature = "async"))]
pub(super) use guard::Observation;
pub use guard::TransactionGuard;
