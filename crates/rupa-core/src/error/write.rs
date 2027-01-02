//! The error of writing a model with the rows nested in it.

use crate::ir::TableRef;

/// Why a model could not be written. Every variant names the table of the
/// row that failed, never a value of it.
///
/// A write of several statements rolls back, so nothing the model wrote is
/// kept. A write of one statement has no transaction: an insert has stored
/// its row when the key it gets back turns out to be `NULL`
/// ([`KeyNotReturned`](Self::KeyNotReturned)) or what it gets back is not
/// readable as the id or the entity, and an update has changed several rows when it fails with
/// [`ResultError::TooManyRows`](crate::ResultError::TooManyRows). Both take an
/// entity that does not match its table.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
#[must_use]
pub enum WriteError {
    /// A model to update has no key: its `#[id]` field is `None`, so its
    /// row is not stored yet. So is the row of a joined field with `update`
    /// alone, while one with `insert` too is inserted. Raised before anything
    /// is sent, except for a row joined to one of a list that the save has to
    /// look for first.
    #[error("a row of `{table}` to update has no key: its `#[id]` field is `None`")]
    NoKey {
        /// The table.
        table: TableRef,
    },
    /// `update::<E>().one(..)` was given a model with nested rows on a
    /// builder that already had assignments or a filter, which such an update
    /// can't take. Raised before anything is sent.
    #[error(
        "the update of `{table}` can't combine a model with nested rows with `set`, `apply`, \
         `filter` or another `one`"
    )]
    Combined {
        /// The table.
        table: TableRef,
    },
    /// The id of the one inserted row was asked of an insert of another
    /// number of rows. Raised before anything is sent.
    #[error("the insert into `{table}` gives back the id of one row, but it has {rows} rows")]
    NotOneRow {
        /// The table.
        table: TableRef,
        /// How many rows the insert has, those nested in them not counted.
        rows: usize,
    },
    /// The statement writing a row wrote none: no row has the key, or the
    /// one that has it belongs to another parent.
    #[error("no row of `{table}` was written: it does not exist, or belongs to another parent")]
    NotFound {
        /// The table.
        table: TableRef,
    },
    /// A stored row in a joined field with write options is not the one that
    /// the updated row refers to: that one refers to another row, or to
    /// none.
    #[error("the joined row of `{table}` is not the one the written row refers to")]
    NotLinked {
        /// The joined table.
        table: TableRef,
    },
    /// The database did not give back the key it generated. MySQL can't for
    /// a key that a default or trigger generates (`Generated::Database`),
    /// which is refused before anything is sent: supply the key instead.
    #[error("the key the database generated for a row of `{table}` can't be read back")]
    KeyNotReturned {
        /// The table.
        table: TableRef,
    },
    /// `returning_model` found no row for a model that was written, because
    /// the model's own joins leave it out, as an `inner_join` that finds no
    /// row does, or because the database stored the row under another key than
    /// the one supplied, as a trigger may. The write is rolled back.
    #[error(
        "the model written to `{table}` can't be read back: its joins leave the row out, or the \
         database changed its key"
    )]
    NotReadBack {
        /// The table.
        table: TableRef,
    },
}
