//! What a `#[query]` that names no entity calls on the select of its rows:
//! the return type picks the builder (`select::<T>()`), and these traits
//! give an entity's and a model's builder the same calls. Not public API.

use crate::aggregate::rows::{FinishRows, RowsOf, SortRows};
use crate::builder::SelectBuilder;
use crate::column::Column;
use crate::cursor::CursorPage;
use crate::entity::Entity;
use crate::expr::{Expr, IntoExpr};
use crate::join::PartOf;
use crate::order::Order;
use crate::page::Paged;
use crate::query::{Query, RowsResult};
use crate::scope::{InJoin, ProjectedInJoin, Within, WithinGroup, WithinJoin, WithinJoinGroup};

use super::aggregate::ModelAggregate;
use super::column::ModelColumn;
use super::select::ModelSelect;
use super::traits::Part;

impl<M: Part> RowsOf<ModelSelect<M>> for M {
    fn rows(builder: ModelSelect<M>) -> ModelSelect<M> {
        builder
    }
}

impl<M: Part, K: ProjectedInJoin<M::Base>> SortRows<K> for ModelSelect<M> {
    fn sort_rows(self, order: Order<K>) -> Self {
        self.order_by(|_| order)
    }
}

impl<M: Part> FinishRows<M> for ModelSelect<M> {
    fn finish<Res: RowsResult<Item = M>>(self) -> Query<Res> {
        self.build()
    }

    fn finish_paged(self) -> Query<Paged<M>> {
        self.paged()
    }

    fn finish_cursor(self) -> Query<CursorPage<M>> {
        self.cursor_page()
    }
}

/// A `#[query]`'s plain name on its rows `R`: a field of `R`'s handles
/// (`<R as Part>::fields`), in the scope the select of `R` reads it in. An
/// entity's column is read as the entity's own; a model's field as it is.
/// Generated code's; not public API.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a column of the rows of `{R}`",
    label = "a joined field or an alias, not a column",
    note = "a `#[query]` reads a plain name as a column or an aggregate field of its rows; walk into a joined field or an alias with a path (`alias::column`)"
)]
pub trait RowField<R> {
    /// The field, as the select reads it.
    type Field;

    /// The field.
    fn row_field(self) -> Self::Field;
}

impl<R: Part, T, K> RowField<R> for Column<InJoin, T, K> {
    type Field = Column<R::Scope, T, K>;

    fn row_field(self) -> Column<R::Scope, T, K> {
        self.rescoped()
    }
}

impl<R, T> RowField<R> for ModelColumn<T> {
    type Field = Self;

    fn row_field(self) -> Self {
        self
    }
}

impl<R, T> RowField<R> for ModelAggregate<T> {
    type Field = Self;

    fn row_field(self) -> Self {
        self
    }
}

/// A `#[query]`'s `filter` on the select of its rows: an entity's, over
/// its columns, or a model's, over its handles. Generated code's; not
/// public API.
#[doc(hidden)]
pub trait QueryFilter<C>: Sized {
    /// Adds the condition.
    fn query_filter(self, cond: C) -> Self;
}

impl<E: Entity, C: IntoExpr<bool, Scope: Within<E>>> QueryFilter<C> for SelectBuilder<E> {
    fn query_filter(self, cond: C) -> Self {
        self.filter(cond)
    }
}

impl<M: Part, S: WithinJoin<M::Base>> QueryFilter<Expr<bool, S>> for ModelSelect<M> {
    fn query_filter(self, cond: Expr<bool, S>) -> Self {
        self.filter(|_| cond)
    }
}

/// A `#[query]`'s `having` on the select of its rows: a model's, whose
/// aggregate fields and handles it reads. Generated code's; not public API.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`having` groups the rows, and `{Self}` reads rows of an entity",
    label = "a `having` condition without groups",
    note = "return a `#[derive(Model)]` struct with aggregate fields (`#[count]`, `#[sum(..)]`, ..), whose `having` reads them"
)]
pub trait QueryHaving<C>: Sized {
    /// Adds the condition on the groups.
    fn query_having(self, cond: C) -> Self;
}

impl<M: Part, S: WithinJoinGroup<M::Base>> QueryHaving<Expr<bool, S>> for ModelSelect<M> {
    fn query_having(self, cond: Expr<bool, S>) -> Self {
        self.having(|_| cond)
    }
}

/// A `#[query]`'s `having` when it counts the groups (`count`) or checks
/// that one exists (`bool`): on an entity's select, over its aggregates,
/// as on a model's. Generated code's; not public API.
#[doc(hidden)]
pub trait GroupsHaving<C>: Sized {
    /// Adds the condition on the groups.
    fn groups_having(self, cond: C) -> Self;
}

impl<E: Entity, C: IntoExpr<bool, Scope: WithinGroup<E>>> GroupsHaving<C> for SelectBuilder<E> {
    fn groups_having(self, cond: C) -> Self {
        self.having(cond)
    }
}

impl<M: Part, S: WithinJoinGroup<M::Base>> GroupsHaving<Expr<bool, S>> for ModelSelect<M> {
    fn groups_having(self, cond: Expr<bool, S>) -> Self {
        self.having(|_| cond)
    }
}

/// A `#[query]`'s `Table::column` on the rows `Self`: `E` is the base or a
/// global join without an alias, found by type among the rows'
/// [`Tables`](Part::Tables) at position `I`. On an entity's rows that is
/// the entity itself; a table there twice is ambiguous. Generated code's;
/// not public API.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{E}` is not a table of the rows of `{Self}`",
    label = "not the base or a global join without an alias",
    note = "a `#[query]` reads `Table::column` of its rows' base or of a global join found by type; read an aliased join, or a joined field, through its name (`alias::column`)"
)]
pub trait Reach<E, I> {
    /// The scope the column is read in.
    type Scope;

    /// `column` of source 0 (a table's handle) as the column of the source
    /// `E` is.
    fn reach<T, K>(column: Column<InJoin, T, K>) -> Column<Self::Scope, T, K>;
}

impl<M: Part, E, I, N> Reach<E, (I, N)> for M
where
    M::Tables: PartOf<E, I, N>,
{
    type Scope = M::Scope;

    fn reach<T, K>(column: Column<InJoin, T, K>) -> Column<M::Scope, T, K> {
        column
            .of_source(<M::Tables as PartOf<E, I, N>>::ID)
            .rescoped()
    }
}
