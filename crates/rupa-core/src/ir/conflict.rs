//! Upserts: the conflict clause of an [`Insert`].

use super::{ExprNode, Insert, TableRef};
use crate::column::{ColumnMeta, Generated};
use crate::entity::{Relation, UniqueKey};
use crate::error::ConflictError;

impl Insert {
    /// Checks the conflict clause against the insert, the same way for every
    /// backend: a target names columns, an update assigns something and
    /// reads only proposed columns the insert sets, and a report covers one
    /// row and returns nothing else. An insert without a conflict clause
    /// passes.
    pub fn check_conflict(&self) -> Result<(), ConflictError> {
        let Some(conflict) = &self.on_conflict else {
            return Ok(());
        };

        if let ConflictTarget::Columns(columns) = &conflict.target
            && columns.is_empty()
        {
            return Err(ConflictError::EmptyTarget);
        }

        if conflict.report == ConflictReport::Outcome {
            if self.rows.len() != 1 {
                return Err(ConflictError::ReportNeedsOneRow {
                    rows: self.rows.len(),
                });
            }

            if self.returning.is_some() {
                return Err(ConflictError::ReportWithReturning);
            }
        }

        if let ConflictAction::Update(set) = &conflict.action {
            if set.is_empty() {
                return Err(ConflictError::EmptyUpdate);
            }

            for (_, value) in set {
                self.check_excluded(value)?;
            }
        }

        Ok(())
    }

    /// Whether the conflict clause's target is provably the only unique key
    /// this insert's rows can conflict on: the upsert builder proved it for
    /// the relation's table, and it still holds for the table, the inserted
    /// columns and the target as they are now. MySQL cannot name a target,
    /// so it renders only a clause for which this holds.
    pub fn sole_key(&self) -> bool {
        self.on_conflict.as_ref().is_some_and(|conflict| {
            conflict
                .proof
                .is_some_and(|proof| proof.holds(&self.table, &self.columns, &conflict.target))
        })
    }

    fn check_excluded(&self, node: &ExprNode) -> Result<(), ConflictError> {
        match node {
            ExprNode::Excluded(column) if !self.columns.contains(column) => {
                Err(ConflictError::NotInserted { column })
            }
            ExprNode::Excluded(_)
            | ExprNode::Column(_)
            | ExprNode::Param(_)
            | ExprNode::JsonPath { .. } => Ok(()),
            ExprNode::Unary(_, inner)
            | ExprNode::Cast(inner, _)
            | ExprNode::VarCharCast(inner, _) => self.check_excluded(inner),
            ExprNode::Binary(_, l, r) | ExprNode::RawOp(_, l, r) => {
                self.check_excluded(l)?;
                self.check_excluded(r)
            }
            ExprNode::In { expr, list, .. } => {
                self.check_excluded(expr)?;
                list.iter().try_for_each(|e| self.check_excluded(e))
            }
            ExprNode::RowCompare { left, right, .. } => left
                .iter()
                .chain(right)
                .try_for_each(|e| self.check_excluded(e)),
            ExprNode::Call(_, args) => args.iter().try_for_each(|e| self.check_excluded(e)),
            ExprNode::Dsl(call) => call.args.iter().try_for_each(|e| self.check_excluded(e)),
        }
    }
}

/// `ON CONFLICT (target) DO ..` (PostgreSQL, SQLite) or
/// `ON DUPLICATE KEY UPDATE ..` (MySQL): an atomic insert-or-update.
///
/// Built by [`OnConflict::new`], which leaves MySQL unable to render it, or
/// by the upsert builder, which proves the target is the relation's only
/// unique key the row can conflict on ([`Insert::sole_key`]).
#[derive(Debug, Clone, PartialEq)]
pub struct OnConflict {
    /// The unique key whose conflict the action handles. A conflict on any
    /// other unique key stays an error.
    pub target: ConflictTarget,
    /// What happens to the existing row.
    pub action: ConflictAction,
    /// What the statement reports back.
    pub report: ConflictReport,
    proof: Option<KeyProof>,
}

impl OnConflict {
    /// A conflict clause with no proof that `target` is the only unique key
    /// (MySQL refuses it with [`ConflictError::AmbiguousTarget`]), reporting
    /// the affected-row count.
    pub fn new(target: ConflictTarget, action: ConflictAction) -> Self {
        Self {
            target,
            action,
            report: ConflictReport::Count,
            proof: None,
        }
    }

    /// Attaches the relation's keys, against which [`Insert::sole_key`]
    /// checks the target. Only the upsert builder knows the relation.
    pub(crate) fn with_proof(mut self, proof: Option<KeyProof>) -> Self {
        self.proof = proof;
        self
    }
}

/// The keys of the relation an upsert was built for: what
/// [`Insert::sole_key`] proves the target against. It names the relation's
/// table, so a clause moved onto another table's insert proves nothing, and
/// it is checked against the insert as it is when rendered, so one whose
/// columns changed is proven afresh.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct KeyProof {
    table: TableRef,
    id_columns: &'static [&'static str],
    columns: &'static [ColumnMeta],
    keys: &'static [UniqueKey],
}

impl KeyProof {
    /// `E`'s keys; `None` unless `E` declares its unique keys
    /// ([`Relation::UNIQUE_KEYS`]).
    pub(crate) fn of<E: Relation>() -> Option<Self> {
        Some(Self {
            table: E::TABLE,
            id_columns: E::ID_COLUMNS,
            columns: E::COLUMNS,
            keys: E::UNIQUE_KEYS?,
        })
    }

    /// Whether `target` is the only unique key a row of `table` setting
    /// `inserted` can conflict on: `table` is the relation's, and `target`
    /// is its only key left once a generated identity key the insert leaves
    /// out is set aside (the database hands out a fresh value for it).
    pub(crate) fn holds(
        &self,
        table: &TableRef,
        inserted: &[&'static str],
        target: &ConflictTarget,
    ) -> bool {
        if *table != self.table {
            return false;
        }

        let identity = |column: &&str| {
            !inserted.contains(column)
                && self
                    .columns
                    .iter()
                    .any(|c| c.name == *column && c.generated == Some(Generated::Identity))
        };
        let primary = (!self.id_columns.iter().all(identity)).then_some((None, self.id_columns));
        let mut candidates = primary
            .into_iter()
            .chain(self.keys.iter().map(|k| (k.name, k.columns)));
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
}

/// What an upsert reports back, besides any `RETURNING` rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ConflictReport {
    /// The affected-row count, as the driver reports it (`u64`).
    Count,
    /// Whether a row was inserted or updated rather than skipped (`bool`).
    Written,
    /// Whether the row was inserted, updated or skipped
    /// ([`Upserted`](crate::query::Upserted)). Needs exactly one row.
    Outcome,
}

/// The unique key an upsert detects its conflict on.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ConflictTarget {
    /// The columns of a unique key, in any order.
    Columns(Vec<&'static str>),
    /// A named unique constraint (`ON CONFLICT ON CONSTRAINT name`). SQLite
    /// cannot name one.
    Constraint(&'static str),
}

/// What an upsert does with the existing row on a conflict.
#[derive(Debug, Clone, PartialEq)]
pub enum ConflictAction {
    /// `DO NOTHING`: the existing row is kept as it is.
    Nothing,
    /// `DO UPDATE SET column = expression, ..`. The expressions may read the
    /// existing row's columns and the row proposed for insertion
    /// ([`ExprNode::Excluded`]); each sees the row as it was before the
    /// update.
    Update(Vec<(&'static str, ExprNode)>),
}
