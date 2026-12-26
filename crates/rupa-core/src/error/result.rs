//! [`ResultError`]: why a query gave no result.

use crate::cursor::CursorError;
use crate::ir::UnboundSlot;
use crate::key::KeyError;
use crate::model::LoadError;
use crate::page::PagedError;

use super::{DecodeError, ErrorKind, RowError, WriteError};

/// Rows or an affected-row count could not be shaped into the query's result
/// type, or the query was refused before it ran ([`ResultError::Key`]).
///
/// `Clone` but not `PartialEq`: a [`RowError`] can carry the driver
/// library's error. Match on the variant instead.
#[derive(Debug, Clone, thiserror::Error)]
#[non_exhaustive]
#[must_use]
pub enum ResultError {
    /// `T` expected exactly one row; none matched.
    #[error("expected exactly one row, found none")]
    NotFound,
    /// `T` or `Option<T>` expected at most one row; more matched.
    #[error("expected at most one row, found more")]
    TooManyRows,
    /// The executor produced rows where a count was expected, or vice versa.
    #[error("executor output does not match the query's result shape")]
    ShapeMismatch,
    /// A column could not be read.
    #[error(transparent)]
    Row(#[from] RowError),
    /// A column could not be decoded into its field type.
    #[error(transparent)]
    Decode(#[from] DecodeError),
    /// A by-id key cannot identify a row of its id type (text longer than a
    /// `VarChar<N>` id), so the query was refused before it ran.
    #[error(transparent)]
    Key(#[from] KeyError),
    /// A keyset-paginated query's cursor or sort keys were refused before
    /// it ran, or a page's cursor could not be written.
    #[error(transparent)]
    Cursor(#[from] CursorError),
    /// A [`Paged`](crate::page::Paged) query was refused before it ran, or
    /// its total was not counted.
    #[error(transparent)]
    Paged(#[from] PagedError),
    /// A model's `#[loaded]` fields could not load.
    #[error(transparent)]
    Load(#[from] LoadError),
    /// A prepared statement was run with fewer values than it has slots.
    #[error(transparent)]
    Unbound(#[from] UnboundSlot),
    /// A model could not be written with the rows nested in it.
    #[error(transparent)]
    Write(#[from] WriteError),
}

impl ResultError {
    /// [`ErrorKind::NotFound`] or [`ErrorKind::TooManyRows`] for those
    /// variants, [`ErrorKind::NotFound`] for a [`WriteError::NotFound`] too,
    /// and [`ErrorKind::Other`] for the rest.
    pub fn kind(&self) -> ErrorKind {
        match self {
            ResultError::NotFound | ResultError::Write(WriteError::NotFound { .. }) => {
                ErrorKind::NotFound
            }
            ResultError::TooManyRows => ErrorKind::TooManyRows,
            _ => ErrorKind::Other,
        }
    }
}
