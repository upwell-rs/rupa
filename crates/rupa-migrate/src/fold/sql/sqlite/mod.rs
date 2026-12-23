//! Reading SQLite's statements.

mod alter;
mod columns;
mod data_types;
mod indexes;
mod keys;
mod read;
mod tables;
mod tokens;

pub(super) use read::read;
