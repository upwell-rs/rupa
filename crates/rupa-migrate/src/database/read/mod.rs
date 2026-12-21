//! Reading a [`DatabaseSchema`](crate::DatabaseSchema) from a database.
//!
//! Every engine's queries return the same rows, so one assembler builds the
//! schema from them. What an engine's catalog can't answer in SQL, its module
//! works out from the rows.

mod assemble;
mod error;
mod mode;
mod mysql;
mod postgres;
mod queries;
mod rows;
mod sqlite;
mod types;

pub(crate) use assemble::assemble;
pub use error::ReadError;
pub(crate) use mode::read;
pub(crate) use queries::{Queries, queries};
pub(crate) use rows::Rows;
