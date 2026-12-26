//! Observing a call that does some work, from its start to its end: [`Work`]
//! describes it, and its `now` and `awaited` run it.

#[cfg(feature = "async")]
mod awaited;
mod describe;
mod migration;
#[cfg(feature = "sync")]
mod now;
mod observation;

#[cfg(all(test, feature = "sync", feature = "async"))]
pub(super) use awaited::Observed;
pub use describe::Work;
pub use migration::{
    MigrationCommand, MigrationDirection, MigrationInfo, MigrationRun, MigrationVersion,
    SchemaChange, SchemaChangeKind,
};
#[cfg(all(test, feature = "sync", feature = "async"))]
pub(super) use now::run_now;
