//! [`CursorPage`], a page of rows and where the next starts.

use super::{Cursor, Keyset};
use crate::entity::FromRow;
use crate::error::{ResultError, RowError};
use crate::query::{Output, Query, QueryResult};
use crate::row::RowCursor;

/// One page of a keyset-paginated query: its rows, and the cursor of the
/// next page when there is one.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq)]
pub struct CursorPage<T> {
    /// The page's rows, in order.
    pub items: Vec<T>,
    /// Where the next page starts; `None` on the last page.
    pub next: Option<Cursor>,
}

impl<T> CursorPage<T> {
    /// A page of `items`, followed by the page at `next` if any.
    pub fn new(items: Vec<T>, next: Option<Cursor>) -> Self {
        Self { items, next }
    }
}

impl<T: FromRow> QueryResult for CursorPage<T> {
    /// A page needs its query's sort keys: run it with `execute`.
    fn from_output(_: Output<'_>) -> Result<Self, ResultError> {
        Err(ResultError::ShapeMismatch)
    }

    fn from_output_in(output: Output<'_>, query: &Query<Self>) -> Result<Self, ResultError> {
        let Some(keyset) = query.keyset() else {
            return Self::from_output(output);
        };
        let Output::Rows(rows) = output else {
            return Err(ResultError::ShapeMismatch);
        };

        page(rows, keyset)
    }
}

pub(super) fn page<T: FromRow>(
    rows: &mut dyn RowCursor<Error = RowError>,
    keyset: &Keyset,
) -> Result<CursorPage<T>, ResultError> {
    let mut items = Vec::new();
    let mut last = None;

    while let Some(row) = rows.next_row() {
        let row = row?;

        if keyset.limit.is_some_and(|limit| items.len() == limit) {
            return Ok(CursorPage::new(items, last));
        }

        if keyset.limit == Some(items.len() + 1) {
            last = Some(keyset.cursor(row)?);
        }

        items.push(T::from_row(row)?);
    }

    Ok(CursorPage::new(items, None))
}
