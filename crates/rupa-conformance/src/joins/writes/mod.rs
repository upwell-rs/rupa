//! Writing models through `.value(..)` and `.one(..)`: flat ones, and those
//! with written `#[loaded]` fields, the same on every backend.
//!
//! A write needs an executor that opens transactions, so these cases run
//! with [`run_writes`](crate::run_writes).

mod atomic;
mod flat;
mod lists;
mod models;
mod nested;
mod owned;
mod plain_sync;

use rupa::{ConstraintKind, ErrorKind, UpdateOf, UpdateValue, Write, WriteError};

use super::*;

pub use atomic::*;
pub use flat::*;
pub use lists::*;
pub use models::*;
pub use nested::*;
pub use owned::*;
pub use plain_sync::loaded_writes_sync;
