//! Dialect-neutral SQL writer, parameterized by a [`Syntax`] for the parts
//! that differ between dialects.

#[cfg(test)]
mod tests;

mod builtins;
mod custom;
mod ddl;
mod expr;
mod lock;
mod name;
mod output;
mod param;
mod qualified;
mod select;
mod source;
mod state;
mod subquery;
mod syntax;
mod upsert;
mod write;

pub(crate) use custom::unnamed;
pub(crate) use ddl::{ColumnNames, Mode as DdlMode};
use expr::prec;
pub use state::MAX_LOWERING_DEPTH;
pub(crate) use state::Writer;
pub(crate) use subquery::single_row;
pub(crate) use syntax::{NullsOrdering, Syntax, UpsertSyntax, common_tx, isolation_sql, quoted};
