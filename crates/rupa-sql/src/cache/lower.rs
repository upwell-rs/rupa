//! Lowering DSL calls before a statement is shaped.

use rupa_core::dialect::Dialect;
use rupa_core::ir::{ConflictAction, ExprNode, FromClause, OnConflict, Statement};

use crate::RenderError;
use crate::writer::MAX_LOWERING_DEPTH;

/// `statement` with every DSL call lowered for `dialect`, recursively.
pub(super) fn lower_statement(
    statement: &Statement,
    dialect: &dyn Dialect,
) -> Result<Statement, RenderError> {
    let mut statement = statement.clone();

    lower_in_place(&mut statement, dialect)?;

    Ok(statement)
}

/// Lowers every DSL call of `statement`, its subqueries' included.
fn lower_in_place(statement: &mut Statement, dialect: &dyn Dialect) -> Result<(), RenderError> {
    let lower = |e: &mut ExprNode| lower_expr(e, dialect, 0);
    let lower_opt = |e: &mut Option<ExprNode>| e.as_mut().map_or(Ok(()), lower);
    match statement {
        Statement::Select(s) | Statement::Exists(s) | Statement::Count(s) => {
            if let FromClause::Join { joins, .. } = &mut s.from {
                for join in joins {
                    lower(&mut join.on)?;
                }
            }

            for e in s.projection.iter_mut().chain(&mut s.group_by) {
                lower(e)?;
            }

            lower_opt(&mut s.filter)?;
            lower_opt(&mut s.having)?;
            lower_opt(&mut s.limit)?;
            lower_opt(&mut s.offset)?;
            for o in &mut s.order_by {
                lower(&mut o.expr)?;
            }
        }
        Statement::Insert(i) => {
            for e in i.rows.iter_mut().flatten() {
                lower(e)?;
            }

            if let Some(OnConflict {
                action: ConflictAction::Update(set),
                ..
            }) = &mut i.on_conflict
            {
                for (_, e) in set {
                    lower(e)?;
                }
            }
        }
        Statement::Update(u) => {
            for (_, e) in &mut u.set {
                lower(e)?;
            }

            lower_opt(&mut u.filter)?;
        }
        Statement::Delete(d) => lower_opt(&mut d.filter)?,
        Statement::Raw(_) | Statement::ApplySecurity(_) | Statement::Lock(_) => {}
    }

    Ok(())
}

fn lower_expr(e: &mut ExprNode, dialect: &dyn Dialect, depth: usize) -> Result<(), RenderError> {
    match e {
        ExprNode::Dsl(call) => {
            if depth >= MAX_LOWERING_DEPTH {
                return Err(RenderError::TooDeep);
            }

            let mut lowered = call.lower(dialect)?;
            lower_expr(&mut lowered, dialect, depth + 1)?;
            *e = lowered;
        }
        ExprNode::Column(_)
        | ExprNode::Param(_)
        | ExprNode::Value(_)
        | ExprNode::Const(_)
        | ExprNode::JsonPath { .. }
        | ExprNode::Excluded(_) => {}
        ExprNode::Unary(_, inner)
        | ExprNode::OfType(inner, _)
        | ExprNode::Cast(inner, _)
        | ExprNode::VarCharCast(inner, _) => {
            lower_expr(inner, dialect, depth)?;
        }
        ExprNode::Binary(_, l, r) | ExprNode::RawOp(_, l, r) => {
            lower_expr(l, dialect, depth)?;
            lower_expr(r, dialect, depth)?;
        }
        ExprNode::In { expr, list, .. } => {
            lower_expr(expr, dialect, depth)?;
            for item in list {
                lower_expr(item, dialect, depth)?;
            }
        }
        ExprNode::RowCompare { left, right, .. } => {
            for item in left.iter_mut().chain(right) {
                lower_expr(item, dialect, depth)?;
            }
        }
        ExprNode::RowIn { left, rows } => {
            for item in left.iter_mut().chain(rows.iter_mut().flatten()) {
                lower_expr(item, dialect, depth)?;
            }
        }
        ExprNode::Call(_, args) => {
            for arg in args {
                lower_expr(arg, dialect, depth)?;
            }
        }
        ExprNode::Aggregate(aggregate) => {
            if let Some(arg) = aggregate.arg.expr_mut() {
                lower_expr(arg, dialect, depth)?;
            }
        }
        ExprNode::Subquery(subquery) => {
            if let Some(tested) = subquery.kind_mut().tested_mut() {
                lower_expr(tested, dialect, depth)?;
            }

            lower_in_place(subquery.query_mut(), dialect)?;
        }
    }

    Ok(())
}
