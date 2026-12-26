//! Async execution: executors, transactions, pools and advisory locks
//! whose methods return futures to `.await`, plus `Blocking` (with the
//! `sync` feature) to drive sync ones from async code.
//!
//! The `sync` module has the same names, for blocking
//! execution. Code that executes imports one mode's names:
//! `use rupa_core::asynchronous::*;`.

pub use crate::exec::asynchronous::{Executor, run_connection};
#[cfg(feature = "sync")]
pub use crate::exec::blocking::Blocking;
pub use crate::lock::asynchronous::{Locking, SessionLock, SessionLocking};
pub use crate::pool::asynchronous::{Connect, OwnedTx, Pool, SingleConnection};
pub use crate::portal::asynchronous::{Portal, Snapshot, within_snapshot};
pub use crate::portal::checkout::asynchronous::PoolCursor;
pub use crate::portal::tx::TxCursor;
pub use crate::security::asynchronous::SecureTransactional;
pub use crate::tx::asynchronous::{Transaction, Transactional, Tx, TxConnection};

#[cfg(feature = "dynamic")]
pub use crate::erased::asynchronous::{BoxExecutor, BoxTx, DynExecutor, DynTransaction};
