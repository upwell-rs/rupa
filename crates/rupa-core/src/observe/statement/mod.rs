//! Observing one statement: `now` and `awaited` around the call that sends
//! it, and [`Fetches`] for the rows read after it.

#[cfg(feature = "async")]
mod awaited;
#[cfg(any(feature = "sync", feature = "async"))]
mod described;
mod fetches;
mod info;
#[cfg(feature = "sync")]
mod now;
mod report;
mod slow;

#[cfg(feature = "async")]
pub use awaited::awaited;
pub use fetches::Fetches;
pub use info::{Operation, SqlText, StatementInfo};
#[cfg(feature = "sync")]
pub use now::now;
pub use report::Report;
pub use slow::Slow;
