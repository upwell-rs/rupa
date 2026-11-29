//! Upserts: `insert::<E>().value(&row).on_conflict(..).do_update(..)`.
//!
//! The insert and the update are one statement, so two writers racing on
//! the same key never both insert: one inserts, the other updates (or skips),
//! at any isolation level. Reading first and then inserting or updating
//! is not safe that way; see the repository docs.

use std::marker::PhantomData;

use super::InsertRows;
use crate::capability::{Insertable, Updatable};
use crate::column::{Column, Generated, Scalar};
use crate::entity::{Entity, Relation};
use crate::expr::{Expr, IntoExpr};
use crate::ir::{
    ColumnRef, ConflictAction, ConflictTarget, ExprNode, Insert, OnConflict, Statement,
};
use crate::query::{AffectedResult, Expect, Query, RowsResult, Upserted};
use crate::value::ScalarColumn;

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

/// The value an upsert proposed for `column`: `EXCLUDED.column` in
/// PostgreSQL and SQLite, the inserted row's alias in MySQL. Only valid in
/// [`OnConflictBuilder::do_update_set`], and only for a column the insert
/// sets.
pub fn excluded<E, T: ScalarColumn>(column: Column<E, T, Scalar>) -> Expr<T> {
    Expr::from_node(ExprNode::Excluded(column.name()))
}

/// `column = expression` in an upsert's update, built with
/// [`Column::to`].
#[derive(Debug, Clone, PartialEq)]
pub struct Assignment<E> {
    column: &'static str,
    value: ExprNode,
    _e: PhantomData<fn() -> E>,
}

impl<E, T: ScalarColumn> Column<E, T, Scalar> {
    /// Assigns `value` to this column in an upsert's update: another column,
    /// [`excluded`] or a bound value.
    pub fn to(self, value: impl IntoExpr<T::Base>) -> Assignment<E> {
        Assignment {
            column: self.name(),
            value: value.into_node(),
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

impl<E: Relation, V: Insertable<E>> InsertRows<E, V> {
    /// Makes the insert an upsert that handles a conflict on the unique key
    /// over `target`: a column of `E` or a tuple of them. Finish it with
    /// [`do_update`](OnConflictBuilder::do_update),
    /// [`do_update_set`](OnConflictBuilder::do_update_set) or
    /// [`do_nothing`](OnConflictBuilder::do_nothing).
    pub fn on_conflict(self, target: impl ColumnSet<E>) -> OnConflictBuilder<E, V> {
        self.conflict(ConflictTarget::Columns(target.names()))
    }

    /// Like [`on_conflict`](Self::on_conflict), on the unique constraint
    /// named `name`. SQLite cannot name a constraint and refuses it.
    pub fn on_constraint(self, name: &'static str) -> OnConflictBuilder<E, V> {
        self.conflict(ConflictTarget::Constraint(name))
    }

    fn conflict(self, target: ConflictTarget) -> OnConflictBuilder<E, V> {
        OnConflictBuilder {
            insert: self.insert,
            target,
            _p: PhantomData,
        }
    }
}

/// An upsert with its conflict target, waiting for its action.
#[derive(Debug, Clone)]
pub struct OnConflictBuilder<E, V> {
    insert: Insert,
    target: ConflictTarget,
    _p: PhantomData<fn() -> (E, V)>,
}

impl<E: Relation, V> OnConflictBuilder<E, V> {
    /// On a conflict, keeps the existing row as it is.
    pub fn do_nothing(self) -> Upsert<E, V> {
        self.action(ConflictAction::Nothing)
    }

    /// On a conflict, overwrites `columns` of the existing row with the
    /// values proposed for them. Every column must be one the insert sets.
    /// Requires `E: Updatable<E>`.
    pub fn do_update(self, columns: impl ColumnSet<E>) -> Upsert<E, V>
    where
        E: Updatable<E>,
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
    /// proposed row with [`excluded`]. Requires `E: Updatable<E>`.
    pub fn do_update_set(self, assignments: impl IntoAssignments<E>) -> Upsert<E, V>
    where
        E: Updatable<E>,
    {
        let set = assignments
            .into_assignments()
            .into_iter()
            .map(|a| (a.column, a.value))
            .collect();

        self.action(ConflictAction::Update(set))
    }

    fn action(mut self, action: ConflictAction) -> Upsert<E, V> {
        let sole_key = sole_key::<E>(&self.target, &self.insert.columns);

        self.insert.on_conflict = Some(OnConflict {
            target: self.target,
            action,
            sole_key,
            report: false,
        });

        Upsert {
            insert: self.insert,
            _p: PhantomData,
        }
    }
}

/// Whether `target` is provably the only unique key a row setting
/// `inserted` can conflict on: `E` declares its unique keys, and `target` is
/// the only one left once a generated identity key the insert leaves out
/// is set aside (the database hands out a fresh value for it).
fn sole_key<E: Relation>(target: &ConflictTarget, inserted: &[&'static str]) -> bool {
    let Some(keys) = E::UNIQUE_KEYS else {
        return false;
    };

    let identity = |column: &&str| {
        !inserted.contains(column)
            && E::COLUMNS
                .iter()
                .any(|c| c.name == *column && c.generated == Some(Generated::Identity))
    };
    let primary = (!E::ID_COLUMNS.iter().all(identity)).then_some((None, E::ID_COLUMNS));
    let mut candidates = primary
        .into_iter()
        .chain(keys.iter().map(|k| (k.name, k.columns)));
    let (Some((name, columns)), None) = (candidates.next(), candidates.next()) else {
        return false;
    };

    match target {
        ConflictTarget::Columns(target) => {
            target.len() == columns.len() && columns.iter().all(|c| target.contains(c))
        }
        ConflictTarget::Constraint(target) => name == Some(*target),
    }
}

/// A finished upsert; choose what it returns.
#[derive(Debug, Clone)]
pub struct Upsert<E, V> {
    insert: Insert,
    _p: PhantomData<fn() -> (E, V)>,
}

impl<E: Relation, V> Upsert<E, V> {
    /// Finishes as an affected-row result (`u64` or `bool`), counted as the
    /// driver reports it: PostgreSQL and SQLite count a row once whether it
    /// was inserted or updated, and not at all when skipped; MySQL counts an
    /// updated row twice (see [`Upserted`]).
    pub fn build<R: AffectedResult>(self) -> Query<R> {
        Query::new(Statement::Insert(self.insert), Expect::Affected)
    }

    /// Finishes, returning the affected-row count (see [`build`](Self::build)).
    pub fn affected(self) -> Query<u64> {
        self.build()
    }

    /// Finishes, reporting whether the one row was inserted, updated or
    /// skipped, where the dialect can tell (see [`Upserted`]). An insert of
    /// several rows is refused before it runs.
    pub fn outcome(mut self) -> Query<Upserted> {
        if let Some(conflict) = &mut self.insert.on_conflict {
            conflict.report = true;
        }

        Query::new(Statement::Insert(self.insert), Expect::Upserted)
    }

    /// Returns the stored rows as `E`: inserted or updated, but not those
    /// `do_nothing` skipped. Requires a dialect with `RETURNING`; others
    /// fail when rendered.
    pub fn returning<R: RowsResult<Item = E>>(mut self) -> Query<R> {
        self.insert.returning = Some(E::COLUMNS.iter().map(|c| ColumnRef::new(c.name)).collect());

        Query::new(Statement::Insert(self.insert), R::EXPECT)
    }
}

impl<E: Entity, V> Upsert<E, V> {
    /// Returns the one stored row; `None` when `do_nothing` skipped it (see
    /// [`returning`](Self::returning)).
    pub fn returning_one(self) -> Query<Option<E>> {
        self.returning()
    }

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
