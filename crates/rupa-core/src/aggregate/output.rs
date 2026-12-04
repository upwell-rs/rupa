//! `#[derive(Aggregate)]` structs: one row per group, decoded into a struct
//! whose fields are the grouping keys and aggregates, through
//! `.aggregate::<V>()` on a select or a join.

use std::fmt;
use std::marker::PhantomData;

use crate::builder::{SelectBuilder, and_filter, count_param, counting, cursor_page, paged};
use crate::cursor::{Cursor, CursorError, CursorPage, FieldKey, Keyset, Position};
use crate::entity::{Entity, FromRow};
use crate::expr::{Expr, ExprOps, IntoExpr};
use crate::ir::{ColumnRef, ExprNode, Select, SourceId, Statement};
use crate::join::{Sources, Src};
use crate::order::Order;
use crate::page::{Page, Paged, PagedError};
use crate::query::{Query, RowsResult};
use crate::scope::{Out, WithinAggregate};

/// A struct a grouped select decodes into, from rows of type `R` (the
/// entity of a select, or the row tuple of a join); written by
/// `#[derive(Aggregate)]`. `M` marks where each field's entity is in `R`.
///
/// Its fields are, in order, the projection: grouping keys
/// (`#[group_by(Author::NAME)]`) and aggregates (`#[count(Book::ID)]`,
/// `#[sum(..)]`, ..). Each field has a handle (`BooksPerAuthor::BOOKS`)
/// that `having` and `order_by` take, rendered as the field's expression.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a `#[derive(Aggregate)]` struct over rows of `{R}`",
    label = "groups decode into `{Self}`",
    note = "a grouped query (`.aggregate::<V>()`, or `having` in `#[query]`) returns one `#[derive(Aggregate)]` struct per group, whose fields are its grouping keys and aggregates"
)]
pub trait Aggregated<R, M>: FromRow {
    /// The field names, in projection order; a handle names one.
    const FIELDS: &'static [&'static str];

    /// How a cursor reads each field, in projection order.
    const FIELD_KEYS: &'static [FieldKey];

    /// The grouping keys.
    fn group_by() -> Vec<ExprNode>;

    /// The fields' expressions, in order.
    fn projection() -> Vec<ExprNode>;
}

/// A select or join grouped by the keys of the `#[derive(Aggregate)]`
/// struct `V` and decoded into it: `R` is the row type, `S` the source
/// handles (`(Src<E, 0>,)` for a select of `E`). Add conditions on the
/// groups with [`having`](Self::having), sort with
/// [`order_by`](Self::order_by), and finish with [`all`](Self::all),
/// [`optional`](Self::optional), [`one`](Self::one), [`paged`](Self::paged)
/// or [`count`](Self::count).
pub struct AggregateBuilder<V, R, S> {
    select: Select,
    after: Option<Result<Position, CursorError>>,
    _p: Marker<V, R, S>,
}

/// What an [`AggregateBuilder`] builds for, held by type only.
type Marker<V, R, S> = PhantomData<fn() -> (V, R, S)>;

impl<V, R, S> fmt::Debug for AggregateBuilder<V, R, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AggregateBuilder")
            .field("select", &self.select)
            .finish()
    }
}

impl<E: Entity> SelectBuilder<E> {
    /// Groups by the keys of `V`, a `#[derive(Aggregate)]` struct, and
    /// selects its fields: one `V` per group.
    ///
    /// ```ignore
    /// select::<Book>()
    ///     .aggregate::<BooksPerAuthor>()
    ///     .having(BooksPerAuthor::BOOKS.gt(5))
    ///     .order_by(BooksPerAuthor::BOOKS.desc())
    ///     .all()
    /// ```
    pub fn aggregate<V: FromRow>(self) -> AggregateBuilder<V, (E,), (Src<E, 0>,)> {
        AggregateBuilder::new(self.select, self.after)
    }
}

impl<V, R, S: Sources> AggregateBuilder<V, R, S> {
    pub(crate) fn new(select: Select, after: Option<Result<Position, CursorError>>) -> Self {
        Self {
            select,
            after,
            _p: PhantomData,
        }
    }

    /// Adds a condition over each group; repeated calls are ANDed. It
    /// reads `V`'s fields (`having(BooksPerAuthor::BOOKS.gt(5))`) or
    /// aggregates over the first source (`having(count(Book::ID).gt(5))`);
    /// both render as the expression, never as an output name.
    pub fn having(
        mut self,
        cond: impl IntoExpr<bool, Scope: WithinAggregate<V, S::First>>,
    ) -> Self {
        and_filter(&mut self.select.having, cond.into_node());
        self
    }

    /// [`having`](Self::having), over the source handles, for aggregates of
    /// a joined entity: `.having_with(|(book, author)| count(author.col(Author::ID)).gt(1))`.
    pub fn having_with<C>(mut self, cond: impl FnOnce(S) -> Expr<bool, C>) -> Self
    where
        C: WithinAggregate<V, S::First>,
    {
        and_filter(&mut self.select.having, cond(S::handles()).into_node());
        self
    }

    /// Adds a sort key: a field of `V` (`BooksPerAuthor::BOOKS.desc()`), or
    /// an aggregate or grouping key over the first source.
    pub fn order_by<K: WithinAggregate<V, S::First>>(mut self, order: Order<K>) -> Self {
        self.select.order_by.push(order.into_ir());
        self
    }

    /// [`order_by`](Self::order_by), over the source handles.
    pub fn order_by_with<K: WithinAggregate<V, S::First>>(
        mut self,
        order: impl FnOnce(S) -> Order<K>,
    ) -> Self {
        self.select.order_by.push(order(S::handles()).into_ir());
        self
    }

    /// Returns at most `n` groups.
    pub fn limit(mut self, n: u64) -> Self {
        self.select.limit = Some(count_param(n));
        self
    }

    /// Skips the first `n` groups.
    pub fn offset(mut self, n: u64) -> Self {
        self.select.offset = Some(count_param(n));
        self
    }

    /// Returns one [`Page`] of groups: its `limit` after its `offset`.
    pub fn page(self, page: Page) -> Self {
        self.limit(page.limit).offset(page.offset)
    }

    /// Builds with the result shape taken from `Res`.
    ///
    /// Name `Res` here (`.build::<Vec<V>, _>()`) or in the query's own type:
    /// `query.execute` can't infer it from how its result is used.
    pub fn build<Res: RowsResult<Item = V>, M>(self) -> Query<Res>
    where
        V: Aggregated<R, M>,
    {
        Query::new(Statement::Select(self.grouped::<M>()), Res::EXPECT)
    }

    /// The [`page`](Self::page) of groups and how many groups there are
    /// over every page: a [`Paged`]. The total is `COUNT(*) OVER ()`, which
    /// runs after `GROUP BY` and `HAVING`, so it counts groups; a page past
    /// the end counts them with a second statement, as
    /// [`count`](Self::count) does. Without a limit the page is every group
    /// from the offset on. See
    /// [`SelectBuilder::paged`](crate::builder::SelectBuilder::paged).
    pub fn paged<M>(self) -> Query<Paged<V>>
    where
        V: Aggregated<R, M>,
    {
        let after = self.after.is_some().then_some(PagedError::AfterCursor);

        paged(self.grouped::<M>(), after)
    }

    /// Starts after `cursor`, a [`CursorPage::next`] of this same query;
    /// `None` starts at the first group. Takes effect in
    /// [`cursor_page`](Self::cursor_page).
    pub fn after<'c>(mut self, cursor: impl Into<Option<&'c Cursor>>) -> Self {
        self.after = cursor.into().map(Cursor::position);
        self
    }

    /// One keyset page of groups: at most `limit` after the
    /// [`after`](Self::after) cursor, and the cursor of the next page. See
    /// [`cursor`](crate::cursor).
    ///
    /// The sort keys are fields of `V` and must fix every grouping key,
    /// which tells any two groups apart: hold it, or determine it as a
    /// column of a source whose key they hold or reach through a join (see
    /// [`cursor`](crate::cursor)). They may sort by aggregates too,
    /// and the condition on the position then goes in `HAVING`. If they
    /// don't, or the cursor is not one of this query, the query fails with
    /// [`ResultError::Cursor`](crate::ResultError::Cursor) before it runs.
    pub fn cursor_page<M>(mut self) -> Query<CursorPage<V>>
    where
        V: Aggregated<R, M>,
    {
        let after = self.after.take();
        let select = self.grouped::<M>();
        let keyset = Keyset::of_groups(&select, S::KEYS, V::FIELDS, V::FIELD_KEYS);

        cursor_page(select, after, keyset)
    }

    /// The number of groups, after `having`: `SELECT COUNT(*) FROM (..
    /// GROUP BY .. HAVING ..) AS counted`. Ordering, limit and offset are
    /// discarded.
    pub fn count<M>(self) -> Query<i64>
    where
        V: Aggregated<R, M>,
    {
        counting(self.grouped::<M>())
    }

    /// The select grouped by `V`'s keys and projecting its fields, with
    /// every field handle in `having` and `order_by` replaced by the
    /// field's expression.
    fn grouped<M>(mut self) -> Select
    where
        V: Aggregated<R, M>,
    {
        let projection = V::projection();

        if let Some(having) = &mut self.select.having {
            resolve::<V, R, M>(having, &projection);
        }

        for order in &mut self.select.order_by {
            resolve::<V, R, M>(&mut order.expr, &projection);
        }

        self.select.group_by.extend(V::group_by());
        self.select.projection = projection;

        self.select
    }

    /// Every group.
    pub fn all<M>(self) -> Query<Vec<V>>
    where
        V: Aggregated<R, M>,
    {
        self.build::<_, M>()
    }

    /// At most one group; more is
    /// [`ResultError::TooManyRows`](crate::error::ResultError::TooManyRows).
    pub fn optional<M>(self) -> Query<Option<V>>
    where
        V: Aggregated<R, M>,
    {
        self.build::<_, M>()
    }

    /// Exactly one group. Without grouping keys there is always one.
    pub fn one<M>(self) -> Query<V>
    where
        V: Aggregated<R, M>,
    {
        self.build::<_, M>()
    }
}

/// Replaces each field handle of `V` in `node` by the field's expression.
/// The expression is cloned: it stands in the projection too.
fn resolve<V: Aggregated<R, M>, R, M>(node: &mut ExprNode, projection: &[ExprNode]) {
    if let ExprNode::Column(column) = node
        && column.source == SourceId::OUTPUT
    {
        let field = V::FIELDS.iter().position(|name| *name == column.name);

        if let Some(expr) = field.and_then(|i| projection.get(i)) {
            *node = expr.clone();
        }

        return;
    }

    node.children_mut(|child| resolve::<V, R, M>(child, projection));
}

/// The handle of field `name` of the `#[derive(Aggregate)]` struct `V`;
/// generated code's.
#[doc(hidden)]
pub const fn output_field<T, V>(name: &'static str) -> Expr<T, Out<V>> {
    Expr::from_node(ExprNode::Column(ColumnRef::of(SourceId::OUTPUT, name)))
}

/// `x`'s expression, reading source `source`: the field of type `F` of a
/// `#[derive(Aggregate)]` struct, over a column of the entity found there.
/// A field of another type than the expression's fails to compile.
/// Generated code's.
#[doc(hidden)]
pub fn field_at<F, X: ExprOps<Ty = F>>(x: X, source: SourceId) -> ExprNode {
    let mut node = x.into_expr_node();

    at_source(&mut node, source);

    node
}

fn at_source(node: &mut ExprNode, source: SourceId) {
    match node {
        ExprNode::Column(column) | ExprNode::JsonPath { column, .. } => column.source = source,
        _ => node.children_mut(|child| at_source(child, source)),
    }
}

/// A grouping key's expression, or a column a grouped primary key
/// determines, reading source `source`; the field's type is checked where
/// it is read (`ReadAs`). Generated code's.
#[doc(hidden)]
pub fn group_key<X: ExprOps>(x: X, source: SourceId) -> ExprNode {
    let mut node = x.into_expr_node();

    at_source(&mut node, source);

    node
}
