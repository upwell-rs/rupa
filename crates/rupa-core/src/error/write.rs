//! The error of writing a model with the rows nested in it.

use crate::ir::TableRef;

/// Why a model could not be written. Every variant names the table of the
/// row that failed, never a value of it.
///
/// A write of several statements rolls back, so nothing the model wrote is
/// kept. A write of one statement has no transaction: an insert has stored
/// its row when the key it gets back turns out to be `NULL`
/// ([`KeyNotReturned`](Self::KeyNotReturned)) or not readable as the entity's
/// id type, and an update has changed several rows when it fails with
/// [`ResultError::TooManyRows`](crate::ResultError::TooManyRows). Both take an
/// entity that does not match its table.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
#[must_use]
pub enum WriteError {
    /// A model to update has no key: its `#[id]` field is `None`, so its
    /// row is not stored yet. Raised before anything is sent.
    #[error("a row of `{table}` to update has no key: its `#[id]` field is `None`")]
    NoKey {
        /// The table.
        table: TableRef,
    },
    /// `update::<E>().model(..)` was asked of a builder that already had
    /// assignments or a filter, which a model's update can't take. Raised
    /// before anything is sent.
    #[error(
        "the update of `{table}` can't combine `.model(..)` with `set`, `apply`, `one` or `filter`"
    )]
    Combined {
        /// The table.
        table: TableRef,
    },
    /// The statement writing a row wrote none: no row has the key, or the
    /// one that has it belongs to another parent.
    #[error("no row of `{table}` was written: it does not exist, or belongs to another parent")]
    NotFound {
        /// The table.
        table: TableRef,
    },
    /// A joined row to update is not the row that the model's own row
    /// refers to.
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
}
