//! Reading SQLite's catalog.

mod catalog;
mod definition;

pub(super) use catalog::{QUERIES, complete_indexes, resolve_references};
