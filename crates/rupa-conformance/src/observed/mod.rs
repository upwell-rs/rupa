//! What a SQL driver reports through `tracing`: one observation for each
//! statement it sends for the application, transaction, connection, checkout
//! that waited in vain, migration and schema change, and none for rupa's own
//! bookkeeping, with no value, run-time text or name, connection setting or
//! database message in it. The memory backend sends no SQL, so it does not run
//! these.
//!
//! The cases are written once and emitted for both modes. Each observes only
//! the calls it captures, on the thread or future that makes them.

mod checkouts;
mod connections;
mod failing_streams;
mod locks;
#[cfg(feature = "migrations")]
mod migration;
mod nested;
mod reported;
mod run;
mod scripts;
mod statements;
mod streams;
mod transactions;
mod work;

/// The subscriber of `rupa-core`'s own tests of its spans.
#[path = "../../../rupa-core/src/observe/spans/tests/capture.rs"]
mod capture;

use crate::fixture::NewNote;

pub use checkouts::{impatient_pool_of_one, run_observed_checkout, run_observed_checkout_sync};
pub use connections::{
    run_observed_connection, run_observed_connection_sync, run_observed_connection_timeout,
    run_observed_initialized_connection,
};
#[cfg(feature = "migrations")]
pub use migration::{
    run_observed_cancelled_migration, run_observed_migration, run_observed_migration_sync,
};
pub use run::{run_observed, run_observed_sync};
pub use scripts::{run_observed_script, run_observed_script_sync};

/// Fixed text that reads no table and no row, on every database.
const NOTHING: &str = "SELECT 1 FROM (SELECT 1) AS empty_of_rows WHERE 1 = 0";

/// A note titled `title`.
fn note(title: &str) -> NewNote {
    NewNote {
        title: title.to_owned(),
        pinned: false,
    }
}

/// Runs a block with `$capture` as the thread's subscriber.
macro_rules! captured_sync {
    ($capture:ident, $body:block) => {
        $capture.during(|| $body)
    };
}

/// Runs a block of a future with `$capture` as its subscriber, on whichever
/// thread polls it.
macro_rules! captured_async {
    ($capture:ident, $body:block) => {
        tracing::instrument::WithSubscriber::with_subscriber(async { $body }, $capture.dispatch())
            .await
    };
}

use {captured_async, captured_sync};
