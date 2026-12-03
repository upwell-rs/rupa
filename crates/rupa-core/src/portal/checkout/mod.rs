//! Streaming on a pool: each mode's `PoolCursor`, which checks a connection
//! out when it is first read and owns it, with the cursor that borrows it,
//! until it is dropped.
//!
//! The pair is self-referential, so it lives in a `self_cell`, which can't
//! be generic: the connection is boxed as a trait object, the cursor too,
//! and the connection's error travels through the cell as a [`Lost`] that
//! the `PoolCursor`, which knows the pool's type, restores.

#[cfg(feature = "async")]
pub(crate) mod asynchronous;
mod lost;
#[cfg(feature = "sync")]
pub(crate) mod sync;

use lost::{Erasing, Lost};
