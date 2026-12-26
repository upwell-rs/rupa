//! Upserts: `insert::<E>().values(&row).on_conflict(..).do_update(..)`.
//!
//! The insert and the update are one statement, so two writers racing on
//! the same key never both insert: one inserts, the other updates (or skips),
//! at any isolation level. Reading first and then inserting or updating
//! is not safe that way; see the repository docs.

use std::marker::PhantomData;

use super::InsertRows;
use crate::arity::{Marker, One};
use crate::capability::{CanUpdateColumns, Insertable};
use crate::column::{Column, SetExpr};
use crate::entity::{Entity, Relation};
use crate::ir::{
    ColumnRef, ConflictAction, ConflictReport, ConflictTarget, ExprNode, Insert, KeyProof,
    OnConflict, Statement,
};
use crate::query::{AffectedResult, Expect, Query, RowsResult, Upserted};
use crate::scope::Within;

/// One column of `E`, or a tuple or array of them: a conflict target or the
/// columns an upsert overwrites.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a set of columns of `{E}`",
    note = "pass a column handle of `{E}` (`{E}::FIELD`) or a tuple of them"
)]
pub trait ColumnSet<E> {
    /// The column names, in order.
    fn names(&self) -> Vec<&'static str>;
}

impl<E, T, K> ColumnSet<E> for Column<E, T, K> {
    fn names(&self) -> Vec<&'static str> {
        vec![self.name()]
    }
}

impl<E, T, K, const N: usize> ColumnSet<E> for [Column<E, T, K>; N] {
    fn names(&self) -> Vec<&'static str> {
        self.iter().map(Column::name).collect()
    }
}

macro_rules! column_set_tuples {
    ($($name:ident),+) => {
        impl<E, $($name: ColumnSet<E>),+> ColumnSet<E> for ($($name,)+) {
            #[allow(non_snake_case, reason = "the tuple's elements, named by their types")]
            fn names(&self) -> Vec<&'static str> {
                let ($($name,)+) = self;
                let mut names = Vec::new();
                $(names.extend($name.names());)+

                names
            }
        }
    };
}

column_set_tuples!(A);
column_set_tuples!(A, B);
column_set_tuples!(A, B, C);
column_set_tuples!(A, B, C, D);
column_set_tuples!(A, B, C, D, F);
column_set_tuples!(A, B, C, D, F, G);
column_set_tuples!(A, B, C, D, F, G, H);
column_set_tuples!(A, B, C, D, F, G, H, I);

/// `column = expression` in an upsert's update, built with
/// [`Column::to`].
#[derive(Debug, Clone, PartialEq)]
#[must_use = "an assignment does nothing until `do_update_set` takes it"]
pub struct Assignment<E> {
    column: &'static str,
    value: ExprNode,
    _e: PhantomData<fn() -> E>,
}

impl<E, T, K> Column<E, T, K> {
    /// Assigns `value` to this column in an upsert's update: another column
    /// of `E`, [`excluded`](super::excluded) or a bound value. What fits is what
    /// [`set_expr`](super::UpdateBuilder::set_expr) takes ([`SetExpr`]).
    pub fn to(self, value: impl SetExpr<T, K, Scope: Within<E>>) -> Assignment<E> {
        Assignment {
            column: self.name(),
            value: value.node_for(&self),
            _e: PhantomData,
        }
    }
}

/// One [`Assignment`] of `E`, or an array or `Vec` of them.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a list of assignments to `{E}`",
    note = "build assignments with `{E}::FIELD.to(value)`"
)]
pub trait IntoAssignments<E> {
    /// The assignments, in order.
    fn into_assignments(self) -> Vec<Assignment<E>>;
}

impl<E> IntoAssignments<E> for Assignment<E> {
    fn into_assignments(self) -> Vec<Assignment<E>> {
        vec![self]
    }
}

impl<E, const N: usize> IntoAssignments<E> for [Assignment<E>; N] {
    fn into_assignments(self) -> Vec<Assignment<E>> {
        self.into()
    }
}

impl<E> IntoAssignments<E> for Vec<Assignment<E>> {
    fn into_assignments(self) -> Vec<Assignment<E>> {
        self
    }
}

impl<E: Relation, V: Insertable<E>, N> InsertRows<E, V, N> {
    /// Makes the insert an upsert that handles a conflict on the unique key
    /// over `target`: a column of `E` or a tuple of them. Finish it with
    /// [`do_update`](OnConflictBuilder::do_update),
    /// [`do_update_set`](OnConflictBuilder::do_update_set) or
    /// [`do_nothing`](OnConflictBuilder::do_nothing).
    pub fn on_conflict(self, target: impl ColumnSet<E>) -> OnConflictBuilder<E, V, N> {
        self.conflict(ConflictTarget::Columns(target.names()))
    }

    /// Like [`on_conflict`](Self::on_conflict), on the unique constraint
    /// named `name`. SQLite cannot name a constraint and refuses it.
    pub fn on_constraint(self, name: &'static str) -> OnConflictBuilder<E, V, N> {
        self.conflict(ConflictTarget::Constraint(name))
    }

    fn conflict(self, target: ConflictTarget) -> OnConflictBuilder<E, V, N> {
        OnConflictBuilder {
            insert: self.insert,
            target,
            _p: PhantomData,
        }
    }
}

/// An upsert with its conflict target, waiting for its action.
#[derive(Debug, Clone)]
#[must_use = "an upsert does nothing until it is built into a query and executed"]
pub struct OnConflictBuilder<E, V, N = One> {
    insert: Insert,
    target: ConflictTarget,
    _p: Marker<E, V, N>,
}

impl<E: Relation, V, N> OnConflictBuilder<E, V, N> {
    /// On a conflict, keeps the existing row as it is.
    pub fn do_nothing(self) -> Upsert<E, V, N> {
        self.action(ConflictAction::Nothing)
    }

    /// On a conflict, overwrites `columns` of the existing row with the
    /// values proposed for them. Every column must be one the insert sets.
    /// Requires the table's `update_columns` capability ([`CanUpdateColumns`]).
    pub fn do_update(self, columns: impl ColumnSet<E>) -> Upsert<E, V, N>
    where
        E: CanUpdateColumns,
    {
        let set = columns
            .names()
            .into_iter()
            .map(|c| (c, ExprNode::Excluded(c)))
            .collect();

        self.action(ConflictAction::Update(set))
    }

    /// On a conflict, applies `assignments` (`E::FIELD.to(value)`) to the
    /// existing row. Each sees the row as it was before the update; read the
    /// proposed row with [`excluded`](super::excluded). Requires the table's
    /// `update_columns` capability ([`CanUpdateColumns`]).
    pub fn do_update_set(self, assignments: impl IntoAssignments<E>) -> Upsert<E, V, N>
    where
        E: CanUpdateColumns,
    {
        let set = assignments
            .into_assignments()
            .into_iter()
            .map(|a| (a.column, a.value))
            .collect();

        self.action(ConflictAction::Update(set))
    }

    fn action(mut self, action: ConflictAction) -> Upsert<E, V, N> {
        self.insert.on_conflict =
            Some(OnConflict::new(self.target, action).with_proof(KeyProof::of::<E>()));

        Upsert {
            insert: self.insert,
            _p: PhantomData,
        }
    }
}

/// A finished upsert; choose what it returns. `N` says whether it was given
/// [`One`] value or [`Many`](crate::Many): only one has an
/// [`outcome`](Self::outcome).
#[derive(Debug, Clone)]
#[must_use = "an upsert does nothing until it is built into a query and executed"]
pub struct Upsert<E, V, N = One> {
    insert: Insert,
    _p: Marker<E, V, N>,
}

impl<E: Relation, V, N> Upsert<E, V, N> {
    /// Finishes as an affected-row result. The count is dialect-specific:
    /// PostgreSQL, SQLite and memory count a row once whether it was
    /// inserted or updated, and not at all when skipped; MySQL counts an
    /// updated row 2 and a skipped or unchanged one 1. A `bool` is whether
    /// any row was written; MySQL cannot tell for `do_nothing`, which it
    /// refuses with [`ConflictError::OutcomeUnknown`](crate::ConflictError::OutcomeUnknown)
    /// before running.
    ///
    /// Name `R` here (`.build::<u64>()`) or in the query's own type:
    /// `query.execute` can't infer it from how its result is used.
    pub fn build<R: AffectedResult>(mut self) -> Query<R> {
        if let Some(conflict) = &mut self.insert.on_conflict {
            conflict.report = if R::ANY_ROW {
                ConflictReport::Written
            } else {
                ConflictReport::Count
            };
        }

        Query::new(Statement::Insert(self.insert), Expect::Affected)
    }

    /// Finishes, returning the affected-row count, which is dialect-specific
    /// (see [`build`](Self::build)).
    pub fn affected(self) -> Query<u64> {
        self.build()
    }

    /// Returns the stored rows as `E`: inserted or updated, but not those
    /// `do_nothing` skipped. Requires a dialect with `RETURNING`; others
    /// fail when rendered.
    ///
    /// Name `R` here (`.returning::<Vec<E>>()`) or in the query's own type:
    /// `query.execute` can't infer it from how its result is used.
    pub fn returning<R: RowsResult<Item = E>>(mut self) -> Query<R> {
        self.insert.returning = Some(E::COLUMNS.iter().map(|c| ColumnRef::new(c.name)).collect());

        Query::new(Statement::Insert(self.insert), R::EXPECT)
    }
}

impl<E: Relation, V> Upsert<E, V> {
    /// Finishes, reporting whether the one row was inserted, updated or
    /// skipped, where the dialect can tell (see [`Upserted`]).
    pub fn outcome(mut self) -> Query<Upserted> {
        if let Some(conflict) = &mut self.insert.on_conflict {
            conflict.report = ConflictReport::Outcome;
        }

        Query::new(Statement::Insert(self.insert), Expect::Upserted)
    }
}

impl<E: Entity, V> Upsert<E, V> {
    /// Returns the one stored row; `None` when `do_nothing` skipped it (see
    /// [`returning`](Self::returning)).
    pub fn returning_one(self) -> Query<Option<E>> {
        self.returning()
    }
}

impl<E: Entity, V, N> Upsert<E, V, N> {
    /// Returns every stored row (see [`returning`](Self::returning)).
    pub fn returning_all(self) -> Query<Vec<E>> {
        self.returning()
    }
}

/// What `#[query(upsert)]` without `entity = ..` requires of its
/// parameter's type: that it is the relation the upsert writes.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a relation, so the `upsert` cannot take its entity from the parameter",
    label = "the parameter's type",
    note = "for a companion struct, name the entity: `#[query(upsert, entity = MyEntity, ..)]`"
)]
pub trait UpsertEntity {}

impl<T: Relation> UpsertEntity for T {}

/// Checks [`UpsertEntity`] where `#[query(upsert)]` infers the entity.
#[doc(hidden)]
pub fn upsert_entity<T: UpsertEntity>() {}

#[cfg(test)]
mod tests;
