//! Folding the SQL of a migration: each statement is read into a
//! [`Change`](change::Change) of the schema, which then runs through the
//! operations plan steps use.
//!
//! A statement ends in one of three ways. It is applied, it is skipped since
//! it changes nothing the schema so far holds, or it can't be read. Building
//! a schema refuses the last, naming the statement, and checking is uncertain
//! from there on.
//!
//! An engine's reader is all another dialect adds: [`Script`] asks it for the
//! change of each statement.

mod ahead;
mod apply;
mod change;
mod clauses;
mod cursor;
mod docs;
mod lifetime;
mod mask;
pub(super) mod mentions;
mod mysql;
mod named;
mod objects;
mod postgres;
mod quotes;
mod reach;
mod reader;
mod schedule;
mod script;
mod sqlite;
mod statement;
mod syntax;
mod whole;

#[cfg(test)]
mod tests;

use objects::Objects;
use script::Script;

pub(super) use reader::Reader;
pub(super) use script::Extent;
use script::Scripts;
pub use syntax::SyntaxError;
