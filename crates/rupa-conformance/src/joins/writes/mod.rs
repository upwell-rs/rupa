//! Writing models through `.values(..)`: flat ones, and those
//! with written `#[loaded]` or joined fields, the same on every backend.
//!
//! A write needs an executor that opens transactions, so these cases run
//! with [`run_writes`](crate::run_writes).

mod atomic;
mod flat;
mod joined;
mod joined_models;
mod joined_new;
mod joined_self;
mod lists;
mod models;
mod nested;
mod owned;
mod plain_sync;
mod repository;
mod returning;
mod several;

use rupa::{
    CanInsert, ConstraintKind, ErrorKind, InsertOf, InsertValue, UpdateOf, UpdateValue, Write,
    WriteError,
};

use super::*;

pub use atomic::*;
pub use flat::*;
pub use joined::*;
pub use joined_models::*;
pub use joined_new::*;
pub use joined_self::*;
pub use lists::*;
pub use models::*;
pub use nested::*;
pub use owned::*;
pub use plain_sync::{joined_writes_sync, loaded_writes_sync};
pub use repository::*;
pub use returning::*;
pub use several::*;
