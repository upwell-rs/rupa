//! Upserts: the conflict clause of an [`Insert`].

use super::{ExprNode, Insert};
use crate::error::ConflictError;

impl Insert {
    /// Checks the conflict clause against the insert, the same way for every
    /// backend: a target names columns, an update assigns something and
    /// reads only proposed columns the insert sets, and a report covers one
    /// row. An insert without a conflict clause passes.
    pub fn check_conflict(&self) -> Result<(), ConflictError> {
        let Some(conflict) = &self.on_conflict else {
            return Ok(());
        };

        if let ConflictTarget::Columns(columns) = &conflict.target
            && columns.is_empty()
        {
            return Err(ConflictError::EmptyTarget);
        }

        if conflict.report && self.rows.len() != 1 {
            return Err(ConflictError::ReportNeedsOneRow {
                rows: self.rows.len(),
            });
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

    fn check_excluded(&self, node: &ExprNode) -> Result<(), ConflictError> {
        match node {
            ExprNode::Excluded(column) if !self.columns.contains(column) => {
                Err(ConflictError::NotInserted { column })
            }
            ExprNode::Excluded(_)
            | ExprNode::Column(_)
            | ExprNode::Param(_)
            | ExprNode::JsonPath { .. } => Ok(()),
            ExprNode::Unary(_, inner) | ExprNode::Cast(inner, _) => self.check_excluded(inner),
            ExprNode::Binary(_, l, r) | ExprNode::RawOp(_, l, r) => {
                self.check_excluded(l)?;
                self.check_excluded(r)
            }
            ExprNode::In { expr, list, .. } => {
                self.check_excluded(expr)?;
                list.iter().try_for_each(|e| self.check_excluded(e))
            }
            ExprNode::Call(_, args) => args.iter().try_for_each(|e| self.check_excluded(e)),
            ExprNode::Dsl(call) => call.args.iter().try_for_each(|e| self.check_excluded(e)),
        }
    }
}

/// `ON CONFLICT (target) DO ..` (PostgreSQL, SQLite) or
/// `ON DUPLICATE KEY UPDATE ..` (MySQL): an atomic insert-or-update.
#[derive(Debug, Clone, PartialEq)]
pub struct OnConflict {
    /// The unique key whose conflict the action handles. A conflict on any
    /// other unique key stays an error.
    pub target: ConflictTarget,
    /// What happens to the existing row.
    pub action: ConflictAction,
    /// Whether the relation declares its unique keys
    /// ([`Relation::UNIQUE_KEYS`](crate::Relation::UNIQUE_KEYS)) and `target`
    /// is the only one the inserted columns can conflict on. MySQL cannot
    /// name a target, so it renders only a target for which this holds.
    pub sole_key: bool,
    /// Also report whether the row was inserted, updated or skipped
    /// ([`Upserted`](crate::query::Upserted)). Needs exactly one row.
    pub report: bool,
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
