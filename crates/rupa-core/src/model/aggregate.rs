//! The handle of a model's aggregate field, and grouping a model's select.

use std::fmt;
use std::marker::PhantomData;

use crate::aggregate::Countable;
use crate::expr::{Expr, ExprOps, IntoExpr};
use crate::ir::{ColumnRef, ExprNode, Select, SourceId};
use crate::scope::{Agg, InJoin};
use crate::value::ScalarColumn;

/// The handle of a model's aggregate field of type `T` (`#[count]`,
/// `#[sum(..)]`, ..), in a model's [`ModelSelect`](super::ModelSelect)
/// closures: the aggregate's expression, which
/// [`having`](super::ModelSelect::having) and
/// [`order_by`](super::ModelSelect::order_by) take, and a condition on rows
/// ([`filter`](super::ModelSelect::filter)) does not.
pub struct ModelAggregate<T> {
    base: SourceId,
    expr: fn(SourceId) -> ExprNode,
    _t: PhantomData<fn() -> T>,
}

impl<T> ModelAggregate<T> {
    /// The handle of the aggregate `expr` builds for the model whose base
    /// is source `base`. Generated code's; not public API.
    #[doc(hidden)]
    pub const fn new(base: SourceId, expr: fn(SourceId) -> ExprNode) -> Self {
        Self {
            base,
            expr,
            _t: PhantomData,
        }
    }
}

impl<T> Clone for ModelAggregate<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for ModelAggregate<T> {}

impl<T> fmt::Debug for ModelAggregate<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModelAggregate")
            .field("expr", &(self.expr)(self.base))
            .finish()
    }
}

impl<T> Countable for ModelAggregate<T> {
    type Counted = Agg<InJoin>;

    fn into_counted(self) -> ExprNode {
        (self.expr)(self.base)
    }
}

impl<T: ScalarColumn> ExprOps for ModelAggregate<T> {
    type Ty = T;
    type Scope = Agg<InJoin>;

    fn into_expr_node(self) -> ExprNode {
        (self.expr)(self.base)
    }
}

impl<T: ScalarColumn> IntoExpr<T::Base> for ModelAggregate<T> {
    type Scope = Agg<InJoin>;

    fn into_node(self) -> ExprNode {
        (self.expr)(self.base)
    }
}

/// The expression of an aggregate field of type `F`: a field of another
/// type than the aggregate's fails to compile. Generated code's; not public
/// API.
#[doc(hidden)]
pub fn aggregate_field<F, X: ExprOps<Ty = F>>(x: X) -> Expr<F, Agg<InJoin>> {
    Expr::from_node(x.into_expr_node())
}

/// Groups `select` when it yields a row per group and no field names its
/// keys (`#[group_by]`): by the primary key of every source the
/// projection reads outside an aggregate, or by the column itself where
/// the source's table has none. The columns of a source whose key is
/// grouped are then one value per group.
pub(crate) fn group(select: &mut Select) {
    if !select.group_by.is_empty() || !select.is_grouped() {
        return;
    }

    let mut keys = Vec::new();

    for node in &select.projection {
        read_columns(node, &mut |column| {
            let key = select
                .from
                .source(column.source)
                .map_or(&[][..], |table| *table.primary_key);

            match key.is_empty() {
                true => push_key(&mut keys, *column),
                false => {
                    for name in key {
                        push_key(&mut keys, ColumnRef::of(column.source, name));
                    }
                }
            }
        });
    }

    select.group_by = keys;
}

fn push_key(keys: &mut Vec<ExprNode>, column: ColumnRef) {
    let key = ExprNode::Column(column);

    if !keys.contains(&key) {
        keys.push(key);
    }
}

/// Calls `f` on each column `node` reads outside an aggregate.
fn read_columns(node: &ExprNode, f: &mut impl FnMut(&ColumnRef)) {
    match node {
        ExprNode::Column(column) | ExprNode::JsonPath { column, .. } => f(column),
        ExprNode::Aggregate(_) => {}
        _ => {
            let _ = node.try_children(|child| {
                read_columns(child, f);
                Ok::<(), ()>(())
            });
        }
    }
}
