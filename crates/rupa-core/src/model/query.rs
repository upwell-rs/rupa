//! What a `#[query]` that names no entity calls on the select of its rows:
//! the return type picks the builder (`select::<T>()`), and these traits
//! give an entity's and a model's builder the same calls. Not public API.

use crate::aggregate::rows::{AsRows, FinishRows, RowsOf, SortRows};
use crate::builder::SelectBuilder;
use crate::cursor::CursorPage;
use crate::entity::Entity;
use crate::expr::{Expr, IntoExpr};
use crate::order::Order;
use crate::page::Paged;
use crate::query::{Query, RowsResult};
use crate::scope::{ProjectedInJoin, Within, WithinJoin, WithinJoinGroup};

use super::select::ModelSelect;
use super::traits::Part;

impl<M: Part> RowsOf<ModelSelect<M>, AsRows<()>> for M {
    type Builder = ModelSelect<M>;

    fn rows(builder: ModelSelect<M>) -> ModelSelect<M> {
        builder
    }
}

impl<M: Part, K: ProjectedInJoin<M::Base>> SortRows<K> for ModelSelect<M> {
    fn sort_rows(self, order: Order<K>) -> Self {
        self.order_by(|_| order)
    }
}

impl<M: Part> FinishRows<M, AsRows<()>> for ModelSelect<M> {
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
