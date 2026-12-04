//! Pages of a select: [`Page`] (limit and offset), [`Paged`] (a page and
//! its total) and keyset pages after a [`Cursor`].

use crate::cursor::{Cursor, CursorError, CursorPage, Keyset, Position};
use crate::entity::{Entity, FromRow};
use crate::ir::{Aggregate, ExprNode, Select, Statement, Window};
use crate::page::{Page, Paged, PagedError};
use crate::query::{Expect, Query};
use crate::value::Value;

use super::{SelectBuilder, and_filter, count_param};

impl<E: Entity> SelectBuilder<E> {
    /// Returns one [`Page`]: its `limit` rows after its `offset`.
    pub fn page(self, page: Page) -> Self {
        self.limit(page.limit).offset(page.offset)
    }

    /// The [`page`](Self::page) and how many rows match over every page:
    /// a [`Paged`]. The total is `COUNT(*) OVER ()`, selected next to the
    /// rows, so it counts the rows the page was cut from. A page past the
    /// end has no row to carry it, and `execute` then runs a second
    /// statement, `SELECT COUNT(*)` with the same filter, on the same
    /// executor.
    ///
    /// Without a limit the page is every row from the offset on, and its
    /// [`Page::limit`] is `u64::MAX`. A grouped select pages its groups,
    /// and the total counts groups: the window runs after `GROUP BY` and
    /// `HAVING`. The query takes no cursor ([`after`](Self::after));
    /// with one it fails with
    /// [`ResultError::Paged`](crate::ResultError::Paged) before it runs.
    pub fn paged(self) -> Query<Paged<E>> {
        let after = self.after.is_some().then_some(PagedError::AfterCursor);

        paged(self.select, after)
    }

    /// Starts after `cursor`, a [`CursorPage::next`] of this same query;
    /// `None` starts at the first row. Takes effect in
    /// [`cursor_page`](Self::cursor_page).
    pub fn after<'c>(mut self, cursor: impl Into<Option<&'c Cursor>>) -> Self {
        self.after = cursor.into().map(Cursor::position);
        self
    }

    /// One keyset page: at most `limit` rows after the
    /// [`after`](Self::after) cursor, and the cursor of the next page. See
    /// [`cursor`](crate::cursor).
    ///
    /// The sort keys must be columns of `E` and hold its primary key or a
    /// unique key of `NOT NULL` columns. If they don't, or the cursor is
    /// not one of this query, the query fails with
    /// [`ResultError::Cursor`](crate::ResultError::Cursor) before it runs.
    pub fn cursor_page(mut self) -> Query<CursorPage<E>> {
        let keyset = Keyset::of::<E>(&mut self.select);

        cursor_page(self.select, self.after, keyset)
    }
}

/// `select` as one keyset page of `keyset`'s keys, after `after`: the
/// condition on the position goes in `WHERE`, or in `HAVING` when a key
/// reads an aggregate. A refused keyset or cursor refuses the query, which
/// filters on `FALSE`.
pub(crate) fn cursor_page<T: FromRow>(
    mut select: Select,
    after: Option<Result<Position, CursorError>>,
    keyset: Result<Keyset, CursorError>,
) -> Query<CursorPage<T>> {
    let limit = match &select.limit {
        Some(ExprNode::Value(Value::I64(n))) => usize::try_from(*n).ok(),
        _ => None,
    };
    let keyset = keyset.and_then(|keyset| {
        if let Some(position) = after {
            let condition = keyset.after(position?)?;
            let clause = match keyset.reads_aggregates() {
                true => &mut select.having,
                false => &mut select.filter,
            };

            and_filter(clause, condition);
        }

        Ok(keyset.limited(limit))
    });

    if let Some(limit) = limit {
        select.limit = Some(count_param(limit as u64 + 1));
    }

    let query = |select| Query::new(Statement::Select(select), Expect::Many);

    match keyset {
        Ok(keyset) => query(select).paginated(Some(keyset), None),
        Err(error) => {
            select.filter = Some(ExprNode::Value(Value::Bool(false)));

            query(select).paginated(None, Some(error))
        }
    }
}

/// `select` as a [`Paged`] query: its projection, then `COUNT(*) OVER ()`,
/// which counts its groups when it is grouped. Refused with `refused`; a
/// refused query filters on `FALSE`.
pub(crate) fn paged<T: FromRow>(
    mut select: Select,
    refused: Option<PagedError>,
) -> Query<Paged<T>> {
    let page = page_of(&select);

    if refused.is_some() {
        select.filter = Some(ExprNode::Value(Value::Bool(false)));
    }

    select.projection.push(ExprNode::Aggregate(Box::new(
        Aggregate::count_rows().over(Window::Whole),
    )));

    Query::new(Statement::Select(select), Expect::Many).counting(Some(page), refused)
}

/// The page `select`'s limit and offset cut; without a limit, every row
/// from the offset on (a limit of `u64::MAX`, which renders as none).
fn page_of(select: &Select) -> Page {
    let count = |node: &Option<ExprNode>| match node {
        Some(ExprNode::Value(Value::I64(n))) => u64::try_from(*n).ok(),
        _ => None,
    };

    Page::new(
        count(&select.limit).unwrap_or(u64::MAX),
        count(&select.offset).unwrap_or(0),
    )
}
