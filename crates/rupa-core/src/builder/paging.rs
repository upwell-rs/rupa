//! Pages of a select: [`Page`] (limit and offset) and keyset pages after a
//! [`Cursor`].

use crate::cursor::{Cursor, CursorPage, Keyset};
use crate::entity::Entity;
use crate::ir::{ExprNode, Statement};
use crate::page::Page;
use crate::query::{Expect, Query};
use crate::value::Value;

use super::{SelectBuilder, and_filter, count_param};

impl<E: Entity> SelectBuilder<E> {
    /// Returns one [`Page`]: its `limit` rows after its `offset`.
    pub fn page(self, page: Page) -> Self {
        self.limit(page.limit).offset(page.offset)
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
        let limit = match &self.select.limit {
            Some(ExprNode::Param(Value::I64(n))) => usize::try_from(*n).ok(),
            _ => None,
        };
        let after = self.after.take();
        let keyset = Keyset::of::<E>(&self.select).and_then(|keyset| {
            if let Some(position) = after {
                and_filter(&mut self.select.filter, keyset.after(position?)?);
            }

            Ok(keyset.limited(limit))
        });

        if let Some(limit) = limit {
            self.select.limit = Some(count_param(limit as u64 + 1));
        }

        let query = |select| Query::new(Statement::Select(select), Expect::Many);

        match keyset {
            Ok(keyset) => query(self.select).paginated(Some(keyset), None),
            Err(error) => {
                self.select.filter = Some(ExprNode::Param(Value::Bool(false)));

                query(self.select).paginated(None, Some(error))
            }
        }
    }
}
