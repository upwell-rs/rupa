//! [`excluded`]: the row an upsert proposed, read in its update.

use std::fmt;
use std::marker::PhantomData;

use crate::aggregate::Countable;
use crate::column::{Column, JsonKind, Scalar};
use crate::expr::Expr;
use crate::ir::ExprNode;

/// The value an upsert proposed for `column`: `EXCLUDED.column` in
/// PostgreSQL and SQLite, the inserted row's alias in MySQL. Only valid in
/// [`OnConflictBuilder::do_update_set`](super::OnConflictBuilder::do_update_set),
/// and only for a column the insert sets.
///
/// For a scalar column it is an [`Expr`] of the field's type. For a JSON
/// column it is an [`ExcludedJson`], so that a document marked
/// `#[column(json)] note: String` isn't taken for text.
pub fn excluded<E, T, K: ExcludedKind>(column: Column<E, T, K>) -> K::Excluded<E, T> {
    K::excluded(column)
}

/// The kind of a column, [`Scalar`] or [`JsonKind`], as [`excluded`] sees it.
pub trait ExcludedKind: Sized {
    /// What [`excluded`] gives for a column of `E`, of type `T` and this
    /// kind.
    type Excluded<E, T>;

    /// The value proposed for `column`.
    fn excluded<E, T>(column: Column<E, T, Self>) -> Self::Excluded<E, T>;
}

impl ExcludedKind for Scalar {
    type Excluded<E, T> = Expr<T, E>;

    fn excluded<E, T>(column: Column<E, T, Self>) -> Expr<T, E> {
        Expr::from_node(ExprNode::Excluded(column.name()))
    }
}

impl ExcludedKind for JsonKind {
    type Excluded<E, T> = ExcludedJson<E, T>;

    fn excluded<E, T>(column: Column<E, T, Self>) -> ExcludedJson<E, T> {
        ExcludedJson {
            column: column.name(),
            _p: PhantomData,
        }
    }
}

/// The document an upsert proposed for a JSON column of `E` whose field has
/// type `T`: what [`excluded`] gives for one.
///
/// It goes where the column itself goes: into a JSON column of the same type,
/// `Option` or not. Where the field is a `Json<T>` (or an `Option` of one) it
/// is also an expression of that type, and converts into an [`Expr`].
#[must_use = "a proposed value does nothing until an assignment takes it"]
pub struct ExcludedJson<E, T> {
    column: &'static str,
    _p: PhantomData<fn() -> (E, T)>,
}

impl<E, T> Clone for ExcludedJson<E, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<E, T> Copy for ExcludedJson<E, T> {}

impl<E, T> fmt::Debug for ExcludedJson<E, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ExcludedJson").field(&self.column).finish()
    }
}

impl<E, T> Countable for ExcludedJson<E, T> {
    type Counted = E;

    fn into_counted(self) -> ExprNode {
        ExprNode::Excluded(self.column)
    }
}
