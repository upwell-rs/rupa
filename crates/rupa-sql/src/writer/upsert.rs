//! The conflict clause of an `INSERT`: `ON CONFLICT` and `ON DUPLICATE KEY
//! UPDATE`.

use rupa_core::ConflictError;
use rupa_core::ir::{ConflictAction, ConflictReport, ConflictTarget, ExprNode, Insert, OnConflict};

use super::expr::prec;
use super::{UpsertSyntax, Writer};
use crate::RenderError;

impl Writer<'_> {
    /// Checks the clause before anything is written, so a refused upsert
    /// never reaches the database.
    pub(super) fn check_upsert(&self, i: &Insert) -> Result<(), RenderError> {
        i.check_conflict()?;

        let Some(conflict) = &i.on_conflict else {
            return Ok(());
        };
        let dialect = self.dialect.id();

        match (self.syntax.upsert(), &conflict.target) {
            (
                UpsertSyntax::OnConflict {
                    constraint_target: false,
                    ..
                },
                ConflictTarget::Constraint(_),
            ) => Err(ConflictError::ConstraintTarget { dialect }.into()),
            (UpsertSyntax::OnConflict { inserted: None, .. }, _)
                if conflict.report == ConflictReport::Outcome
                    && matches!(conflict.action, ConflictAction::Update(_)) =>
            {
                Err(ConflictError::OutcomeUnknown { dialect }.into())
            }
            (UpsertSyntax::DuplicateKey { .. }, _)
                if conflict.report == ConflictReport::Outcome
                    || (conflict.report == ConflictReport::Written
                        && conflict.action == ConflictAction::Nothing) =>
            {
                Err(ConflictError::OutcomeUnknown { dialect }.into())
            }
            (UpsertSyntax::DuplicateKey { alias }, _)
                if i.table.name.eq_ignore_ascii_case(alias.trim_matches('`')) =>
            {
                Err(ConflictError::ReservedTable {
                    dialect,
                    table: i.table.name,
                }
                .into())
            }
            (UpsertSyntax::DuplicateKey { .. }, _) if !i.sole_key() => {
                Err(ConflictError::AmbiguousTarget { dialect }.into())
            }
            (UpsertSyntax::DuplicateKey { .. }, _) => in_order(conflict),
            (UpsertSyntax::OnConflict { .. }, _) => Ok(()),
        }
    }

    /// Written after the target table: ` AS existing` where the dialect
    /// aliases it (not MySQL, which has no target alias).
    pub(super) fn upsert_target_alias(&mut self) {
        if let UpsertSyntax::OnConflict { existing, .. } = self.syntax.upsert() {
            self.sql.push_str(" AS ");
            self.ident(existing);
        }
    }

    /// Written after the rows: ` [AS alias] ON CONFLICT .. | ON DUPLICATE KEY
    /// UPDATE ..`.
    pub(super) fn upsert(&mut self, i: &Insert, conflict: &OnConflict) -> Result<(), RenderError> {
        match self.syntax.upsert() {
            UpsertSyntax::OnConflict { existing, .. } => {
                self.sql.push_str(" ON CONFLICT ");
                self.conflict_target(&conflict.target);
                match &conflict.action {
                    ConflictAction::Nothing => self.sql.push_str(" DO NOTHING"),
                    ConflictAction::Update(set) => {
                        self.sql.push_str(" DO UPDATE SET ");
                        self.assignments(set, "EXCLUDED", existing)?;
                    }
                }
            }
            UpsertSyntax::DuplicateKey { alias } => {
                self.sql.push_str(" AS ");
                self.sql.push_str(alias);
                self.sql.push_str(" ON DUPLICATE KEY UPDATE ");
                match &conflict.action {
                    ConflictAction::Nothing => {
                        let column = i.columns.first().ok_or(RenderError::EmptyInsert)?;
                        self.ident(column);
                        self.sql.push_str(" = ");
                        self.ident(i.table.name);
                        self.sql.push('.');
                        self.ident(column);
                    }
                    ConflictAction::Update(set) => {
                        self.assignments(set, alias, i.table.name)?;
                    }
                }
            }
        }

        Ok(())
    }

    /// ` RETURNING <inserted>`: true for an inserted row, false for an
    /// updated one. `DO NOTHING` returns a row only when it inserted one, so
    /// it needs no `inserted` expression; [`Self::check_upsert`] refuses a
    /// reported `DO UPDATE` on a dialect without one.
    pub(super) fn upsert_report(&mut self) {
        let UpsertSyntax::OnConflict { inserted, .. } = self.syntax.upsert() else {
            return;
        };

        self.sql.push_str(" RETURNING ");
        self.sql.push_str(inserted.unwrap_or("TRUE"));
    }

    fn conflict_target(&mut self, target: &ConflictTarget) {
        match target {
            ConflictTarget::Columns(columns) => {
                self.sql.push('(');
                for (n, c) in columns.iter().enumerate() {
                    if n > 0 {
                        self.sql.push_str(", ");
                    }

                    self.ident(c);
                }

                self.sql.push(')');
            }
            ConflictTarget::Constraint(name) => {
                self.sql.push_str("ON CONSTRAINT ");
                self.ident(name);
            }
        }
    }

    /// `col = expr, ..`, with the existing row's columns qualified by
    /// `existing` (the target's alias, or MySQL's table name) and
    /// `excluded(..)` by `excluded`, the proposed row's name as written
    /// (`EXCLUDED`, or MySQL's quoted row alias).
    fn assignments(
        &mut self,
        set: &[(&'static str, ExprNode)],
        excluded: &'static str,
        existing: &'static str,
    ) -> Result<(), RenderError> {
        self.excluded = Some(excluded);
        self.existing = Some(existing);
        let written = set.iter().enumerate().try_for_each(|(n, (col, value))| {
            if n > 0 {
                self.sql.push_str(", ");
            }

            self.ident(col);
            self.sql.push_str(" = ");
            self.expr(value, prec::ANY)
        });
        self.excluded = None;
        self.existing = None;

        written
    }

    /// `EXCLUDED."col"`; refused outside an upsert's update.
    pub(super) fn excluded(&mut self, column: &'static str) -> Result<(), RenderError> {
        let Some(excluded) = self.excluded else {
            return Err(ConflictError::ExcludedOutsideUpsert { column }.into());
        };

        self.sql.push_str(excluded);
        self.sql.push('.');
        self.ident(column);

        Ok(())
    }
}

/// MySQL applies `ON DUPLICATE KEY UPDATE` assignments left to right, each
/// seeing the ones before it, where PostgreSQL's all see the existing row.
/// An assignment that reads a column an earlier one set would differ, so it
/// is refused.
fn in_order(conflict: &OnConflict) -> Result<(), RenderError> {
    let ConflictAction::Update(set) = &conflict.action else {
        return Ok(());
    };

    for (n, (_, value)) in set.iter().enumerate() {
        if let Some(column) = set[..n].iter().map(|(c, _)| *c).find(|c| reads(value, c)) {
            return Err(ConflictError::AssignmentOrder { column }.into());
        }
    }

    Ok(())
}

/// Whether `node` reads the existing row's `column`.
fn reads(node: &ExprNode, column: &str) -> bool {
    match node {
        ExprNode::Column(c) => c.name == column,
        ExprNode::JsonPath { column: c, .. } => c.name == column,
        ExprNode::Param(_) | ExprNode::Value(_) | ExprNode::Const(_) | ExprNode::Excluded(_) => {
            false
        }
        ExprNode::Unary(_, inner)
        | ExprNode::OfType(inner, _)
        | ExprNode::Cast(inner, _)
        | ExprNode::VarCharCast(inner, _) => reads(inner, column),
        ExprNode::Binary(_, l, r) | ExprNode::RawOp(_, l, r) => {
            reads(l, column) || reads(r, column)
        }
        ExprNode::In { expr, list, .. } => {
            reads(expr, column) || list.iter().any(|e| reads(e, column))
        }
        ExprNode::RowCompare { left, right, .. } => {
            left.iter().chain(right).any(|e| reads(e, column))
        }
        ExprNode::RowIn { left, rows } => left
            .iter()
            .chain(rows.iter().flatten())
            .any(|e| reads(e, column)),
        ExprNode::Call(_, args) => args.iter().any(|e| reads(e, column)),
        ExprNode::Dsl(call) => call.args.iter().any(|e| reads(e, column)),
        ExprNode::Aggregate(aggregate) => aggregate.arg.expr().is_some_and(|e| reads(e, column)),
        ExprNode::Subquery(subquery) => subquery.kind().tested().is_some_and(|e| reads(e, column)),
    }
}
