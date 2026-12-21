//! The handle of a model's column field.

use std::fmt;
use std::marker::PhantomData;

use crate::aggregate::Countable;
use crate::expr::{Expr, ExprOps, IntoCondition, IntoExpr};
use crate::ir::{ColumnRef, ExprNode, SourceId};
use crate::scope::InJoin;
use crate::value::ScalarColumn;

/// The handle of a model's column field of type `T`: the column of the
/// base or of a joined table it reads, in a model's
/// [`ModelSelect`](super::ModelSelect) closures. Its comparisons and
/// orderings are those of a column of type `T` ([`ExprOps`]); a
/// left-joined column, read into an `Option`, compares as a nullable one.
pub struct ModelColumn<T> {
    column: ColumnRef,
    _t: PhantomData<fn() -> T>,
}

impl<T> ModelColumn<T> {
    /// The handle of `column` as source `source`. Generated code's; not
    /// public API.
    #[doc(hidden)]
    pub const fn new(source: SourceId, column: ColumnRef) -> Self {
        Self {
            column: ColumnRef { source, ..column },
            _t: PhantomData,
        }
    }

    /// The column this field reads.
    pub const fn column_ref(&self) -> ColumnRef {
        self.column
    }
}

impl<T> Clone for ModelColumn<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for ModelColumn<T> {}

impl<T> fmt::Debug for ModelColumn<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModelColumn")
            .field("name", &self.column.name)
            .field("source", &self.column.source.0)
            .finish()
    }
}

impl<T> Countable for ModelColumn<T> {
    type Counted = InJoin;

    fn into_counted(self) -> ExprNode {
        ExprNode::Column(self.column)
    }
}

impl<T: ScalarColumn> ExprOps for ModelColumn<T> {
    type Ty = T;
    type Scope = InJoin;

    fn into_expr_node(self) -> ExprNode {
        ExprNode::Column(self.column)
    }
}

impl<T: ScalarColumn> IntoExpr<T::Base> for ModelColumn<T> {
    type Scope = InJoin;

    fn into_node(self) -> ExprNode {
        ExprNode::Column(self.column)
    }
}

impl<T: ScalarColumn<Base = bool>> IntoCondition for ModelColumn<T> {
    type Scope = InJoin;

    fn into_condition(self) -> Expr<bool, InJoin> {
        Expr::from_node(ExprNode::Column(self.column))
    }
}
