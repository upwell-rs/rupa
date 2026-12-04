//! The `SELECT` of a model: its sources, joins and columns.

use crate::cursor::SourceKeys;
use crate::entity::Relation;
use crate::error::ResultError;
use crate::expr::IntoExpr;
use crate::ir::{ColumnRef, ExprNode, FromClause, Join, JoinKind, Select, SourceId, TableRef};
use crate::join::{Admits, JoinOnto, PartOf, Rel};
use crate::row::Row;
use crate::scope::WithinJoin;

use super::traits::Part;

/// The sources, joins and columns of a model's `SELECT`, built by its
/// parts in source order. Generated code's; not public API.
#[doc(hidden)]
#[derive(Debug)]
pub struct Plan {
    base: TableRef,
    joins: Vec<Join>,
    keys: Vec<SourceKeys>,
    projection: Vec<ExprNode>,
    group_by: Vec<ExprNode>,
}

impl Plan {
    /// The plan of model `M`.
    pub(crate) fn of<M: Part>() -> Self {
        let sources = usize::from(M::SOURCES);
        let mut plan = Self {
            base: <M::Base as Relation>::TABLE,
            joins: Vec::with_capacity(sources - 1),
            keys: Vec::with_capacity(sources),
            projection: Vec::with_capacity(M::WIDTH),
            group_by: Vec::new(),
        };

        plan.keys.push(SourceKeys::of::<M::Base>());
        M::plan(&mut plan, SourceId(0), false);

        plan
    }

    /// Joins table `R` as source `base + at`, the next one. `on` numbers
    /// the sources from `base`. Under a left join (`left`) the join is a
    /// left join whatever its `kind`.
    pub fn join<R: Relation>(
        &mut self,
        base: SourceId,
        at: u16,
        kind: JoinKind,
        left: bool,
        mut on: ExprNode,
    ) {
        debug_assert_eq!(
            usize::from(base.0 + at),
            self.joins.len() + 1,
            "a model's joins are added in source order"
        );

        shift(&mut on, base.0);
        self.joins.push(Join {
            kind: if left { JoinKind::Left } else { kind },
            table: R::TABLE,
            on,
        });
        self.keys.push(SourceKeys::of::<R>());
    }

    /// Reads `column` of source `source`.
    pub fn column(&mut self, source: SourceId, column: ColumnRef) {
        self.projection
            .push(ExprNode::Column(ColumnRef { source, ..column }));
    }

    /// Reads `expr`: an aggregate field's.
    pub fn expr(&mut self, expr: ExprNode) {
        self.projection.push(expr);
    }

    /// Groups by `column` of source `source`: a `#[group_by]` field's.
    pub fn group(&mut self, source: SourceId, column: ColumnRef) {
        self.group_by
            .push(ExprNode::Column(ColumnRef { source, ..column }));
    }

    /// Reads every column of `R`, source `source`, in `R::COLUMNS` order.
    pub fn columns<R: Relation>(&mut self, source: SourceId) {
        self.projection.extend(
            R::COLUMNS
                .iter()
                .map(|c| ExprNode::Column(ColumnRef::of(source, c.name))),
        );
    }

    /// Reads the column of `R`, source `source`, that is never `NULL` in
    /// a row of `R`: see [`presence_column`].
    pub fn presence<R: Relation>(&mut self, source: SourceId) {
        let column = R::COLUMNS[presence_of::<R>()].name;

        self.projection
            .push(ExprNode::Column(ColumnRef::of(source, column)));
    }

    /// The `SELECT` and the keys of its sources, in source order.
    pub(crate) fn into_select(self) -> (Select, Vec<SourceKeys>) {
        let from = match self.joins.is_empty() {
            true => FromClause::Table(self.base),
            false => FromClause::Join {
                base: self.base,
                joins: self.joins,
            },
        };

        (
            Select {
                from,
                projection: self.projection,
                filter: None,
                group_by: self.group_by,
                having: None,
                order_by: Vec::new(),
                limit: None,
                offset: None,
            },
            self.keys,
        )
    }
}

/// Renumbers the sources `node` reads by `by`.
pub(crate) fn shift(node: &mut ExprNode, by: u16) {
    if by == 0 {
        return;
    }

    match node {
        ExprNode::Column(column) | ExprNode::JsonPath { column, .. } => column.source.0 += by,
        node => node.children_mut(|child| shift(child, by)),
    }
}

/// The position in `R::COLUMNS` of a column that a row of `R` never
/// leaves `NULL`, which tells a left-joined row that is there from one
/// that is not: the first id column, or else the first `NOT NULL` column.
/// `None` when `R` has neither: such a table can't be the base of a
/// left-joined field, but is any other model's base.
pub(crate) const fn presence_column<R: Relation>() -> Option<usize> {
    let columns = R::COLUMNS;
    let mut first = None;
    let mut i = 0;

    while i < columns.len() {
        let column = &columns[i];

        if column.primary_key && !column.nullable {
            return Some(i);
        }

        if first.is_none() && !column.nullable {
            first = Some(i);
        }

        i += 1;
    }

    first
}

/// [`presence_column`] of `R`, evaluated once per `R`.
///
/// # Panics
///
/// When `R` has no presence column. Only a left-joined part reads one,
/// and a model with no left join never calls this.
fn presence_of<R: Relation>() -> usize {
    const { presence_column::<R>() }.expect(
        "a left-joined table needs an `#[id]` or a non-`Option` column to tell a missing row",
    )
}

/// Fails at compile time when `R` has no [`presence_column`], the
/// column that tells a missing left-joined row; a model evaluates it for
/// each table of a left-joined field. Generated code's; not public API.
#[doc(hidden)]
pub const fn presence_check<R: Relation>() {
    if presence_column::<R>().is_none() {
        panic!(
            "a left-joined table needs an `#[id]` or a non-`Option` column to tell a missing row"
        );
    }
}

/// Whether the presence column of `R` (see [`presence_column`]) at `at` is
/// non-`NULL`. Generated code's; not public API.
#[doc(hidden)]
pub fn present<R: Relation>(row: &dyn Row, at: usize) -> Result<bool, ResultError> {
    let column = &R::COLUMNS[presence_of::<R>()];

    Ok(!row.get(at, column.sql_type)?.is_null())
}

/// The condition joining `J` as source `new` onto the one earlier source,
/// of the sources `S` (a tuple of `Src`), it has a declared relation to.
/// Generated code's; not public API.
#[doc(hidden)]
pub fn onto<S, J, P, D, R>(new: u16) -> ExprNode
where
    S: JoinOnto<J, P, D, R>,
{
    S::on(SourceId(new))
}

/// [`onto`] through the relation `rel` names. Generated code's; not public
/// API.
#[doc(hidden)]
pub fn onto_via<S, J, P, D, R>(rel: Rel<R>, new: u16) -> ExprNode
where
    S: JoinOnto<J, P, D, R>,
{
    let _ = rel;

    S::on(SourceId(new))
}

/// A join condition written in a model (`on <condition>`), over its
/// sources numbered from its base; never an aggregate. Generated code's;
/// not public API.
#[doc(hidden)]
pub fn join_on<M, C>(cond: C) -> ExprNode
where
    M: Part,
    C: IntoExpr<bool, Scope: WithinJoin<M::Base>>,
{
    cond.into_node()
}

/// The source, of the rows `T` (the base and the global joins, an `Option`
/// for a left join), that table `E` is; `F` (`Plain` or `Opt`) says
/// whether the field reading it is an `Option`, which a left join needs.
/// Generated code's; not public API.
#[doc(hidden)]
pub const fn from_source<T, E, I, N, F>() -> u16
where
    T: PartOf<E, I, N>,
    N: Admits<F>,
{
    T::ID.0
}
