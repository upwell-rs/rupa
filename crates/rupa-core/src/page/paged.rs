//! [`Paged`]: one offset page and the number of rows on every page.
//!
//! The total is a window column, `COUNT(*) OVER ()`, selected next to the
//! page's rows, so it counts the same rows the page was cut from. A page
//! past the end has no row to carry it, so the total then comes from a
//! second statement, `SELECT COUNT(*)` with the same filter, run on the same
//! executor ([`Query::finish`]).

use crate::entity::FromRow;
use crate::error::{ResultError, RowError};
use crate::query::{Output, Query, QueryResult};
use crate::row::{Row, RowCursor};
use crate::value::{ScalarColumn, SqlType, Value};

use super::Page;

/// One offset page of a query, and how many rows the query matches over
/// every page: what `.page(page).paged()` and a `#[query(page = $p)]` with
/// a `Paged<T>` result return.
///
/// ```
/// use rupa_core::page::{Page, Paged};
///
/// let second = Paged::new(vec!["c", "d"], 5, Page::number(2, 2));
///
/// assert!(second.has_next());
/// ```
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq)]
pub struct Paged<T> {
    /// The page's rows, in order.
    pub items: Vec<T>,
    /// The rows the query matches without its limit and offset: a
    /// `COUNT(*)`, typed like every count.
    pub total: i64,
    /// The page these are the rows of.
    pub page: Page,
}

impl<T> Paged<T> {
    /// The rows `items` of `page`, out of `total`.
    pub fn new(items: Vec<T>, total: i64, page: Page) -> Self {
        Self { items, total, page }
    }

    /// Whether rows follow this page.
    pub fn has_next(&self) -> bool {
        let seen = u64::try_from(self.items.len())
            .map_or(u64::MAX, |len| self.page.offset.saturating_add(len));

        u64::try_from(self.total).is_ok_and(|total| seen < total)
    }
}

/// Why a [`Paged`] query was refused, or its total not counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum PagedError {
    /// The query has no limit, so it has no page.
    #[error("a paged query needs a limit: give it a `page` or a `limit`")]
    NoLimit,
    /// The query starts after a cursor. A keyset page has no total: read
    /// it with `cursor_page`.
    #[error("a paged query cannot start after a cursor; a cursor page has no total")]
    AfterCursor,
    /// The query is grouped or aggregated, so its rows are not the rows a
    /// `COUNT(*)` counts.
    #[error("a grouped or aggregate query cannot be paged with a total")]
    Grouped,
    /// The page is past the end and its total needs a second statement,
    /// which [`Query::decode`] does not run: run the query with `execute`,
    /// or finish it with [`Query::finish`].
    #[error("the page is past the end and its total needs a second statement")]
    Uncounted,
}

impl<T: FromRow> QueryResult for Paged<T> {
    /// A page needs its query's page: run it with `execute`.
    fn from_output(_: Output<'_>) -> Result<Self, ResultError> {
        Err(ResultError::ShapeMismatch)
    }

    fn from_output_in(output: Output<'_>, query: &Query<Self>) -> Result<Self, ResultError> {
        let Some(page) = query.counted() else {
            return Self::from_output(output);
        };
        let Output::Rows(rows) = output else {
            return Err(ResultError::ShapeMismatch);
        };

        read(rows, page)
    }

    /// An empty page is uncounted unless it is the first page of a positive
    /// limit: then the query matches no row at all.
    fn uncounted(&mut self) -> Option<&mut i64> {
        let past_the_end = self.items.is_empty() && (self.page.offset > 0 || self.page.limit == 0);

        past_the_end.then_some(&mut self.total)
    }
}

/// The page's items, each decoded without the last column, and the total
/// that column holds on every row.
fn read<T: FromRow>(
    rows: &mut dyn RowCursor<Error = RowError>,
    page: Page,
) -> Result<Paged<T>, ResultError> {
    let mut items = Vec::new();
    let mut total = 0;

    while let Some(row) = rows.next_row() {
        let row = row?;
        let Some(width) = row.len().checked_sub(1) else {
            return Err(RowError::IndexOutOfRange { index: 0, len: 0 }.into());
        };

        if items.is_empty() {
            total = i64::from_value(row.get(width, SqlType::I64)?)?;
        }

        items.push(T::from_row(&Leading { row, width })?);
    }

    Ok(Paged::new(items, total, page))
}

/// The first `width` columns of `row`: a page's row without its total.
struct Leading<'a> {
    row: &'a dyn Row,
    width: usize,
}

impl Row for Leading<'_> {
    fn len(&self) -> usize {
        self.width
    }

    fn get(&self, index: usize, ty: SqlType) -> Result<Value, RowError> {
        if index >= self.width {
            return Err(RowError::IndexOutOfRange {
                index,
                len: self.width,
            });
        }

        self.row.get(index, ty)
    }
}
