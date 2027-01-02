//! Behavioural test suite shared by every driver. Each driver's tests supply a
//! [`Harness`] and call [`run`]. Because the same assertions run against the
//! memory backend and real databases, passing everywhere means the backends agree.
//!
//! Cases are written once, against the async [`Executor`]. Sync drivers run them
//! through [`Blocking`], which still calls the driver's own `Executor::execute`.
//!
//! Streamed results are the exception: `Blocking` does not stream, so the
//! `rows_*` cases ([`rows`]) are emitted for both modes, and sync drivers
//! run theirs on a [`SyncHarness`] ([`run_rows_sync`]) next to the async
//! [`run_rows`].

pub mod array_fixture;
pub mod busy;
pub mod cancelled_tx;
mod case_insensitive;
pub mod composite_fixture;
pub mod concurrent;
pub mod database;
pub mod deadline;
pub mod enum_fixture;
pub mod fixture;
pub mod images;
mod joins;
pub mod locks;
#[cfg(feature = "migrations")]
pub mod migrations;
mod nested_cases;
pub mod nested_fixture;
#[cfg(feature = "observed")]
mod observed;
mod planted;
mod row_runners;
pub mod rows;
mod runners;
pub mod scripts;
pub mod set_fixture;
pub mod shared_tx;
pub mod write_intent;

use std::fmt::Debug;
use std::future::Future;

use rupa::Dialect;
use rupa::ExecError;
use rupa::asynchronous::{Executor, Transaction, Transactional};
use rupa::core::ir::ExprNode;
use rupa::core::{Capability, DialectId, ResultError, Value};
use rupa::prelude::*;
use rupa::{IsolationLevel, TxOptions};

pub use array_fixture::Tagged;
pub use busy::{SyncPause, busy_sync};
pub use cancelled_tx::{cancelled_pooled_begin, cancelled_pooled_row_lock, cancelled_tx_control};
pub use case_insensitive::*;
pub use concurrent::run_concurrent_upserts;
pub use database::{DatabaseHarness, run_database, run_pool_cases, run_script};
pub use enum_fixture::{DomainOrder, Order, StatusNote};
pub use fixture::{
    Blob, Cart, CartAddress, CartBuyer, CartCategory, CartCode, CartLine, CartMark, CartOption,
    CartOrder, CartSlot, Document, Entry, File, Item, Label, MYSQL_DDL, NewFile, NewNote,
    NewSetting, Note, NotePatch, POSTGRES_DDL, Price, Review, SQLITE_ATTACH, SQLITE_DDL, SetPinned,
    Setting, SharedFile, Stack, Token, items, prices, reviews, tokens,
};
pub use joins::{
    joined_writes_sync, loaded_writes_sync, loads_on_one_checkout, loads_read_one_snapshot,
};
pub use locks::{
    cancelled_lock, cancelled_unlock, contended_pooled_try, dropped_pooled_lock,
    dropped_pooled_tx_lock, lock_waits, lock_waits_sync, run_locks,
};
pub use nested_fixture::{Consignment, ConsignmentItem};
#[cfg(feature = "observed")]
pub use observed::{
    impatient_pool_of_one, run_observed, run_observed_checkout, run_observed_checkout_sync,
    run_observed_connection, run_observed_connection_sync, run_observed_connection_timeout,
    run_observed_initialized_connection, run_observed_script, run_observed_script_sync,
    run_observed_sync,
};
#[cfg(all(feature = "observed", feature = "migrations"))]
pub use observed::{
    run_observed_cancelled_migration, run_observed_migration, run_observed_migration_sync,
};
pub use row_runners::{
    run_pool_rows, run_pool_rows_sync, run_rows, run_rows_sync, run_run_time_text,
    run_run_time_text_sync, run_single_rows,
};
pub use runners::{run, run_transactions, run_writes};
pub use set_fixture::Grant;
pub use shared_tx::concurrent_owed_rollback;
pub use write_intent::{concurrent_read_then_write, concurrent_read_then_write_sync};

/// Gives the suite a fresh, empty schema per case.
pub trait Harness {
    type Exec: Executor;

    /// Drops and recreates the conformance tables, empty.
    fn reset(&mut self) -> impl Future<Output = ()>;

    fn exec(&mut self) -> &mut Self::Exec;
}

pub use rupa::asynchronous::Blocking;

/// The sync counterpart of [`Harness`], for the cases a sync driver must run
/// on its own executor rather than through [`Blocking`]: streamed results.
pub trait SyncHarness {
    type Exec: rupa::sync::Portal + rupa::sync::Transactional;

    /// Drops and recreates the conformance tables, empty.
    fn reset(&mut self);

    fn exec(&mut self) -> &mut Self::Exec;
}

fn result_error<T: Debug, E: ExecError>(r: Result<T, E>) -> ResultError {
    match r {
        Ok(v) => panic!("expected a result error, got Ok({v:?})"),
        Err(e) => e
            .result_error()
            .cloned()
            .unwrap_or_else(|| panic!("expected a result error, got {e}")),
    }
}

mod cases;

mod tx_cases;
