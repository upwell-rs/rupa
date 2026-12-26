//! Async pools: the [`Pool`] trait and what goes with it, and one connection
//! as a pool.

mod single;
mod traits;

pub use single::SingleConnection;
pub use traits::{
    Connect, OwnedTx, Pool, begin_async, execute_async, execute_bound_async, run_async,
};
