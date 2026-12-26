//! Fake connections for the tests of transactions, and what they fail with.

#[cfg(feature = "async")]
pub(crate) mod asynchronous;
mod error;
mod streamed;
#[cfg(feature = "sync")]
pub(crate) mod sync;

pub(crate) use error::Fake;
pub(crate) use streamed::{OneRow, probe};
