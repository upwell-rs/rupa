//! The write graph: the rows one call writes, in the order they are written,
//! as a sans-IO state machine. Not public API.
//!
//! A model adds its rows to a [`Graph`]. A value only the database knows yet,
//! such as a generated key, is an [`Input`] that refers to the row it comes
//! from, which must be added before. Whoever runs the graph asks it for the
//! next statement and feeds it the outcome, on one connection. A [`Write`]
//! does so with `execute`, in either mode:
//!
//! ```ignore
//! graph.ensure_runnable(dialect)?;
//!
//! while let Some((statement, expect)) = graph.next(dialect)? {
//!     let outcome = conn.execute(statement, expect)?;
//!
//!     graph.feed(outcome)?;
//! }
//!
//! let key = E::Id::from_key(graph.finish()?)?;
//! ```
//!
//! A graph is not atomic by itself: unless
//! [`is_one_statement`](Graph::is_one_statement), it runs in a transaction,
//! rolled back on the first error.
//!
//! Rows that nothing refers to share multi-row inserts, split at the
//! dialect's parameter limit. An operation may depend on whether an earlier
//! update found its row, and is skipped otherwise: that is how a child whose
//! key the application supplies is updated, or else inserted.
//!
//! A column is read back only when something asks for it
//! ([`Graph::column`]) and its row does not supply it: with `RETURNING`
//! where the dialect has it, otherwise with a `SELECT` after the write. A
//! zero supplied for an identity column is read back too, because MySQL
//! generates an id for it.

#[cfg(feature = "async")]
pub(crate) mod asynchronous;
mod batch;
mod columns;
mod delete;
mod finish;
mod identity;
mod kept;
mod keys;
mod nested;
mod op;
#[cfg(any(feature = "sync", feature = "async"))]
mod returning;
mod row;
#[cfg(any(feature = "sync", feature = "async"))]
mod script;
mod state;
#[cfg(feature = "sync")]
pub(crate) mod sync;
#[cfg(all(test, feature = "sync", feature = "async"))]
pub(crate) mod tests;
mod write;
mod yields;

pub(crate) use kept::Kept;
pub use keys::{Input, Link, NodeId, StoredColumn};
#[cfg(any(feature = "sync", feature = "async"))]
pub use returning::{Inserted, Many, OfModels, One};
#[cfg(any(feature = "sync", feature = "async"))]
pub use script::Script;
pub use state::Graph;
pub use write::{InsertOf, UpdateOf, Write};
