//! `SELECT` and get-by-id.

use std::marker::PhantomData;
use std::num::NonZeroUsize;

use crate::capability::CanGet;
use crate::cursor::{CursorError, Position};
use crate::entity::Entity;
use crate::expr::IntoExpr;
use crate::fetch::{Batch, Rows};
use crate::ir::{ColumnRef, ExprNode, FromClause, Select, Statement};
use crate::key::IdArg;
use crate::model::Model;
use crate::order::Order;
use crate::query::{Expect, Query, RowsResult};
use crate::scope::{Projected, Within};

use super::{and_filter, count_param, id_filter, slot_filter};

/// Starts a select of `M` rows: for an [`Entity`], every column of its
/// table in `E::COLUMNS` order (a [`SelectBuilder`]); for a
/// `#[derive(Model)]` struct, its columns and joins (a
/// [`ModelSelect`](crate::model::ModelSelect)).
pub fn select<M: Model>() -> M::Select {
    M::select()
}

impl<E: Entity> SelectBuilder<E> {
    /// Every row of `E`, every column in `E::COLUMNS` order: what
    /// [`select`] starts.
    pub(crate) fn new() -> Self {
        Self {
            select: Select {
                from: FromClause::Table(E::TABLE),
                projection: E::COLUMNS
                    .iter()
                    .map(|c| ExprNode::Column(ColumnRef::new(c.name)))
                    .collect(),
                filter: None,
                group_by: Vec::new(),
                having: None,
                order_by: Vec::new(),
                limit: None,
                offset: None,
            },
            after: None,
            _e: PhantomData,
        }
    }
}

#[derive(Debug, Clone)]
/// A select being built; finish with [`all`](Self::all),
/// [`optional`](Self::optional), [`one`](Self::one) or `exists`, or stream
/// it with [`streamed`](Self::streamed), [`batches`](Self::batches) or
/// [`batched`](Self::batched).
pub struct SelectBuilder<E> {
    pub(crate) select: Select,
    pub(crate) after: Option<Result<Position, CursorError>>,
    _e: PhantomData<fn() -> E>,
}

impl<E: Entity> SelectBuilder<E> {
    /// Adds a condition over the columns of `E`; repeated calls are ANDed.
    /// A condition over another table's columns fails to compile.
    pub fn filter(mut self, cond: impl IntoExpr<bool, Scope: Within<E>>) -> Self {
        and_filter(&mut self.select.filter, cond.into_node());
        self
    }

    /// Adds `cond` when it is `Some`, like [`filter`](Self::filter); `None`
    /// adds nothing. For a condition that depends on an optional input:
    /// `.filter_opt(title.map(|t| Book::TITLE.eq(t)))`.
    pub fn filter_opt(self, cond: Option<impl IntoExpr<bool, Scope: Within<E>>>) -> Self {
        match cond {
            Some(cond) => self.filter(cond),
            None => self,
        }
    }

    /// Adds a sort key over the columns of `E`, or an aggregate of them
    /// (`count(Book::ID).desc()`, sorting groups); repeated calls sort by
    /// each in turn. A sort key over another table's columns fails to
    /// compile.
    pub fn order_by<S: Projected<E>>(mut self, order: Order<S>) -> Self {
        self.select.order_by.push(order.into_ir());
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

    /// Builds with the result shape taken from `R`; used by generated code,
    /// which reads `R` off the method's return type.
    ///
    /// Name `R` here (`.build::<Vec<E>>()`) or in the query's own type:
    /// `query.execute` can't infer it from how its result is used.
    pub fn build<R: RowsResult<Item = E>>(self) -> Query<R> {
        Query::new(Statement::Select(self.select), R::EXPECT)
    }

    /// Every matching row.
    pub fn all(self) -> Query<Vec<E>> {
        self.build()
    }

    /// At most one row; more is [`ResultError::TooManyRows`](crate::ResultError::TooManyRows).
    pub fn optional(self) -> Query<Option<E>> {
        self.build()
    }

    /// Exactly one row; none is
    /// [`ResultError::NotFound`](crate::ResultError::NotFound), more is
    /// [`ResultError::TooManyRows`](crate::ResultError::TooManyRows).
    pub fn one(self) -> Query<E> {
        self.build()
    }

    /// Every matching row, streamed one at a time: [`Query::streamed`].
    pub fn streamed(self) -> Query<Rows<E>>
    where
        E: Send,
    {
        self.all().streamed()
    }

    /// Every matching row, streamed in batches of `size`: [`Query::batches`].
    pub fn batches(self, size: NonZeroUsize) -> Query<Rows<Vec<E>>>
    where
        E: Send,
    {
        self.all().batches(size)
    }

    /// Every matching row, streamed in batches of `N`: [`Query::batched`].
    pub fn batched<const N: usize>(self) -> Query<Rows<Batch<N, E>>>
    where
        E: Send,
    {
        self.all().batched()
    }

    /// Whether any row (or, grouped, any group) matches. The projection,
    /// ordering, limit and offset are discarded.
    pub fn exists(mut self) -> Query<bool> {
        self.select.projection.clear();
        self.select.order_by.clear();
        self.select.limit = None;
        self.select.offset = None;
        Query::new(Statement::Exists(self.select), Expect::Exists)
    }
}

/// The row of `E` with the given id, if any. Requires the table's `get`
/// capability ([`CanGet`]).
///
/// `id` is any [key](crate::key) of `E::Id`: the id (`&E::Id`), or a
/// borrowed form such as `&str` for a `String` id, so a caller holding a
/// `&str` needs no `String`. A key that cannot identify a row (text longer
/// than a `VarChar<N>` id) makes the query fail with
/// [`ResultError::Key`](crate::ResultError::Key) before it runs.
///
/// ```ignore
/// get::<Stack>("main").execute(&db)?;      // `String` id, no allocation by the caller
/// get::<User>(&42).execute(&db)?;
/// get::<Item>(&("main", "a.b")).execute(&db)?;   // composite id, borrowed parts
/// ```
pub fn get<E: Entity + CanGet>(id: &(impl IdArg<E::Id> + ?Sized)) -> Query<Option<E>> {
    let mut builder = select::<E>();
    let (filter, refused) = id_filter::<E, _>(id);

    and_filter(&mut builder.select.filter, filter);

    builder.optional().refusing(refused)
}

/// [`get`] built once: the row of `E` whose id columns equal slots `0..`,
/// which a call binds to the key's values
/// ([`get_key`](crate::key::get_key)). Not public API.
#[doc(hidden)]
pub fn get_slots<E: Entity + CanGet>() -> Query<Option<E>> {
    let mut builder = select::<E>();

    and_filter(&mut builder.select.filter, slot_filter(E::ID_COLUMNS, 0));

    builder.optional()
}
