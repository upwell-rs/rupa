//! The suite through a type-erased [`Database`](rupa::Database): every driver's pool,
//! boxed executors and boxed (owned) transactions.
//!
//! [`run_database`] runs the executor and transaction suites on one checked-out
//! connection ([`BoxExecutor`](rupa::asynchronous::BoxExecutor)), then the cases below, which use the
//! pool itself: owned transactions, repositories over the pool, and
//! connection reuse after a dropped transaction.

mod enums;
mod pool;

pub use pool::*;
