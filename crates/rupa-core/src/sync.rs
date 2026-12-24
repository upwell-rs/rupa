//! Blocking execution: executors, transactions, pools and advisory locks
//! whose methods return their result directly.
//!
//! The `asynchronous` module has the same names, for
//! async execution. Code that executes imports one mode's names:
//! `use rupa_core::sync::*;`.

pub use crate::connection::complete_now;
pub use crate::exec::sync::{Executor, run_connection};
pub use crate::lock::sync::{Locking, SessionLock, SessionLocking};
pub use crate::pool::sync::{Connect, OwnedTx, Pool};
pub use crate::portal::checkout::sync::PoolCursor;
pub use crate::portal::sync::{Portal, begin_snapshot, within_snapshot};
pub use crate::portal::tx::TxCursor;
pub use crate::security::sync::SecureTransactional;
pub use crate::tx::sync::{Transaction, Transactional, Tx, TxConnection};

#[cfg(feature = "dynamic")]
pub use crate::erased::sync::{BoxExecutor, BoxTx, DynExecutor, DynTransaction};
