//! Observing one statement: `now` and `awaited` around the call that sends
//! it.

#[cfg(feature = "async")]
mod awaited;
mod info;
#[cfg(feature = "sync")]
mod now;
mod observation;
mod report;
mod slow;

#[cfg(all(test, feature = "sync", feature = "async"))]
pub(super) use awaited::Observed;
#[cfg(feature = "async")]
pub use awaited::awaited;
pub use info::{Operation, SqlText, StatementInfo};
#[cfg(feature = "sync")]
pub use now::now;
#[cfg(all(test, feature = "sync", feature = "async"))]
pub(super) use now::run_now;
pub use report::Report;
pub use slow::Slow;
