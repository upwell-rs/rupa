//! What a schema so far holds by name beside its tables and types: views,
//! sequences, functions, triggers and the rest of [`ObjectKind`]. Each is known
//! here alone, with the migration that made it and what it depends on.
//!
//! Temporary relations of any kind are among them, in the schema
//! [`TEMPORARY`](super::lifetime::TEMPORARY), and so are the indexes on what
//! isn't a table, since SQL uses the statements it has for tables on them too.
//!
//! [`ObjectKind`]: crate::ObjectKind

mod key;
mod links;
mod list;
mod queries;

pub(super) use key::{Argument, Arguments, Key, Kind, Match};
pub(super) use links::{Depends, Links, Target};
pub(super) use list::{Object, Objects};
pub(super) use queries::{
    Column, Natural, Origin, Output, Place, Query, Reference, Scope, Seen, Source,
};
