//! The select builder of a derived model.

use std::fmt;
use std::marker::PhantomData;
use std::num::NonZeroUsize;

use crate::builder::{and_filter, count_param, cursor_page, paged};
use crate::cursor::{Cursor, CursorError, CursorPage, Keyset, Position, SourceKeys};
use crate::fetch::{Batch, Rows};
use crate::ir::{Select, SourceId, Statement};
use crate::join::JoinCondition;
use crate::order::Order;
use crate::page::{Page, Paged, PagedError};
use crate::query::{Expect, Query, RowsResult};
use crate::scope::ProjectedInJoin;

use super::plan::Plan;
use super::traits::Part;

/// A select of model `M` rows being built: its base table, joins and
/// columns come from the model; filters, orderings and pages are added
/// here. [`select::<M>()`](crate::select) starts one.
///
/// The closures receive the model's handle struct, one field per column
/// field, joined field and aliased join (`|o| o.customer.name.eq("Ada")`).
/// Paging counts base rows: a model joins only to-one relations, so each
/// row is one base row.
pub struct ModelSelect<M> {
    select: Select,
    keys: Vec<SourceKeys>,
    after: Option<Result<Position, CursorError>>,
    _m: PhantomData<fn() -> M>,
}

impl<M> fmt::Debug for ModelSelect<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModelSelect")
            .field("model", &std::any::type_name::<M>())
            .field("select", &self.select)
            .finish_non_exhaustive()
    }
}

impl<M: Part> Default for ModelSelect<M> {
    fn default() -> Self {
        Self::new()
    }
}

impl<M: Part> ModelSelect<M> {
    /// Every row of the model, unfiltered: what [`select`](crate::select)
    /// starts.
    pub fn new() -> Self {
        let (select, keys) = Plan::of::<M>().into_select();

        Self {
            select,
            keys,
            after: None,
            _m: PhantomData,
        }
    }

    /// Adds a condition (`AND`ed with the others) over the model's
    /// handles, or plain columns of its base table.
    pub fn filter(mut self, cond: impl JoinCondition<M::Fields, M::Base>) -> Self {
        and_filter(
            &mut self.select.filter,
            cond(M::fields(SourceId(0))).into_node(),
        );
        self
    }

    /// Adds `cond` when it is `Some`, like [`filter`](Self::filter); `None`
    /// adds nothing.
    pub fn filter_opt(self, cond: Option<impl JoinCondition<M::Fields, M::Base>>) -> Self {
        match cond {
            Some(cond) => self.filter(cond),
            None => self,
        }
    }

    /// Adds a sort key, after the earlier ones.
    pub fn order_by<K: ProjectedInJoin<M::Base>>(
        mut self,
        order: impl FnOnce(M::Fields) -> Order<K>,
    ) -> Self {
        self.select
            .order_by
            .push(order(M::fields(SourceId(0))).into_ir());
        self
    }

    /// Returns at most `n` rows.
    pub fn limit(mut self, n: u64) -> Self {
        self.select.limit = Some(count_param(n));
        self
    }

    /// Skips the first `n` rows.
    pub fn offset(mut self, n: u64) -> Self {
        self.select.offset = Some(count_param(n));
        self
    }

    /// Returns one [`Page`]: its `limit` rows after its `offset`.
    pub fn page(self, page: Page) -> Self {
        self.limit(page.limit).offset(page.offset)
    }

    /// The [`page`](Self::page) and how many rows match over every page,
    /// as [`SelectBuilder::paged`](crate::builder::SelectBuilder::paged)
    /// counts them.
    pub fn paged(self) -> Query<Paged<M>> {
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
    /// [`after`](Self::after) cursor, and the cursor of the next page. The
    /// sort keys must fix a unique key of every source, held or reached
    /// through a join condition, as for a join. If they don't, or the
    /// cursor is not one of this query, the query fails with
    /// [`ResultError::Cursor`](crate::ResultError::Cursor) before it runs.
    pub fn cursor_page(mut self) -> Query<CursorPage<M>> {
        let keyset = Keyset::of_sources(&mut self.select, &self.keys);

        cursor_page(self.select, self.after, keyset)
    }

    /// Builds with the result shape taken from `R`; used by generated code,
    /// which reads `R` off the method's return type.
    pub fn build<R: RowsResult<Item = M>>(self) -> Query<R> {
        Query::new(Statement::Select(self.select), R::EXPECT)
    }

    /// Every matching row.
    pub fn all(self) -> Query<Vec<M>> {
        self.build()
    }

    /// At most one row; more is [`ResultError::TooManyRows`](crate::ResultError::TooManyRows).
    pub fn optional(self) -> Query<Option<M>> {
        self.build()
    }

    /// Exactly one row; none is
    /// [`ResultError::NotFound`](crate::ResultError::NotFound), more is
    /// [`ResultError::TooManyRows`](crate::ResultError::TooManyRows).
    pub fn one(self) -> Query<M> {
        self.build()
    }

    /// Every matching row, streamed one at a time: [`Query::streamed`].
    pub fn streamed(self) -> Query<Rows<M>>
    where
        M: Send,
    {
        self.all().streamed()
    }

    /// Every matching row, streamed in batches of `size`: [`Query::batches`].
    pub fn batches(self, size: NonZeroUsize) -> Query<Rows<Vec<M>>>
    where
        M: Send,
    {
        self.all().batches(size)
    }

    /// Every matching row, streamed in batches of `N`: [`Query::batched`].
    pub fn batched<const N: usize>(self) -> Query<Rows<Batch<N, M>>>
    where
        M: Send,
    {
        self.all().batched()
    }

    /// Whether any row matches. The projection, ordering, limit and offset
    /// are discarded.
    pub fn exists(mut self) -> Query<bool> {
        self.select.projection.clear();
        self.select.order_by.clear();
        self.select.limit = None;
        self.select.offset = None;
        Query::new(Statement::Exists(self.select), Expect::Exists)
    }
}
