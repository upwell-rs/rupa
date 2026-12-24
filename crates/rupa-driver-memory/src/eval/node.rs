//! The walk over an expression's nodes, and three-valued logic.

use std::cmp::Ordering;

use rupa_core::ir::{BinOp, ExprNode, SubqueryKind, UnOp};
use rupa_core::{SqlType, Value};

use super::Scope;
use super::cast::{cast, json_path, varchar_cast};
use super::compare::{compare, is_in, row_compare, row_in};
use crate::MemoryError;

pub(super) fn null_bool() -> Value {
    Value::Null(SqlType::Bool)
}

/// `Some(b)` for a boolean, `None` for NULL.
fn truth(v: &Value) -> Result<Option<bool>, MemoryError> {
    match v {
        Value::Bool(b) => Ok(Some(*b)),
        Value::Null(_) => Ok(None),
        other => Err(MemoryError::Type(format!(
            "expected a boolean, got {other:?}"
        ))),
    }
}

pub(super) fn from_truth(t: Option<bool>) -> Value {
    t.map_or_else(null_bool, Value::Bool)
}

/// Whether a filter keeps the row: only TRUE does; FALSE and NULL drop it.
pub(crate) fn keeps(scope: &dyn Scope, filter: Option<&ExprNode>) -> Result<bool, MemoryError> {
    match filter {
        None => Ok(true),
        Some(f) => Ok(truth(&eval(scope, f)?)? == Some(true)),
    }
}

/// FALSE wins over NULL in either position.
///
/// x IN (a, b) = x = a OR x = b, with the usual NULL rules.
pub(crate) fn eval(scope: &dyn Scope, node: &ExprNode) -> Result<Value, MemoryError> {
    Ok(match node {
        ExprNode::Column(c) => scope.column(*c)?,
        ExprNode::Value(v) | ExprNode::Const(v) => v.clone(),
        ExprNode::Param(slot) => return Err(MemoryError::UnboundSlot(*slot)),
        ExprNode::Unary(UnOp::Not, e) => from_truth(truth(&eval(scope, e)?)?.map(|b| !b)),
        ExprNode::Unary(UnOp::IsNull, e) => Value::Bool(eval(scope, e)?.is_null()),
        ExprNode::Unary(UnOp::IsNotNull, e) => Value::Bool(!eval(scope, e)?.is_null()),
        ExprNode::Binary(BinOp::And, l, r) => {
            match (truth(&eval(scope, l)?)?, truth(&eval(scope, r)?)?) {
                (Some(false), _) | (_, Some(false)) => Value::Bool(false),
                (Some(true), Some(true)) => Value::Bool(true),
                _ => null_bool(),
            }
        }
        ExprNode::Binary(BinOp::Or, l, r) => {
            match (truth(&eval(scope, l)?)?, truth(&eval(scope, r)?)?) {
                (Some(true), _) | (_, Some(true)) => Value::Bool(true),
                (Some(false), Some(false)) => Value::Bool(false),
                _ => null_bool(),
            }
        }
        ExprNode::Binary(BinOp::Like, l, r) => match (eval(scope, l)?, eval(scope, r)?) {
            (Value::Null(_), _) | (_, Value::Null(_)) => null_bool(),
            (Value::Text(s), Value::Text(p)) => Value::Bool(like(&s, &p)?),
            (a, b) => return Err(MemoryError::Type(format!("LIKE on {a:?} and {b:?}"))),
        },
        ExprNode::Binary(op, l, r) => {
            let (a, b) = (eval(scope, l)?, eval(scope, r)?);
            if a.is_null() || b.is_null() {
                return Ok(null_bool());
            }

            let ord = compare(&a, &b)?;
            Value::Bool(match op {
                BinOp::Eq => ord == Ordering::Equal,
                BinOp::Ne => ord != Ordering::Equal,
                BinOp::Lt => ord == Ordering::Less,
                BinOp::Le => ord != Ordering::Greater,
                BinOp::Gt => ord == Ordering::Greater,
                BinOp::Ge => ord != Ordering::Less,
                BinOp::And | BinOp::Or | BinOp::Like => unreachable!("handled above"),
            })
        }
        ExprNode::In {
            expr,
            list,
            negated,
        } => {
            let x = eval(scope, expr)?;

            is_in(&x, list.iter().map(|item| eval(scope, item)), *negated)?
        }
        ExprNode::RowCompare { op, left, right } => row_compare(scope, *op, left, right)?,
        ExprNode::RowIn { left, rows } => row_in(scope, left, rows)?,
        ExprNode::JsonPath {
            column,
            path,
            as_text,
        } => json_path(scope.column(*column)?, path, *as_text)?,
        ExprNode::OfType(e, _) => eval(scope, e)?,
        ExprNode::Cast(e, ty) => cast(eval(scope, e)?, *ty)?,
        ExprNode::VarCharCast(e, len) => varchar_cast(eval(scope, e)?, *len)?,
        ExprNode::Dsl(call) => {
            let eval_fn = call.def.eval.ok_or(MemoryError::Unsupported(format!(
                "DSL function `{}` has no memory-backend `eval`",
                call.def.name
            )))?;
            let args = call
                .args
                .iter()
                .map(|a| eval(scope, a))
                .collect::<Result<Vec<_>, _>>()?;
            eval_fn(&args)?
        }
        ExprNode::RawOp(op, ..) => {
            return Err(MemoryError::Unsupported(format!("raw SQL operator `{op}`")));
        }
        ExprNode::Excluded(column) => scope.excluded(column)?,
        ExprNode::Aggregate(aggregate) => scope.aggregate(aggregate)?,
        ExprNode::Call(name, _) => {
            return Err(MemoryError::Unsupported(format!(
                "raw SQL function `{name}`"
            )));
        }
        ExprNode::Subquery(subquery) => {
            let rows = scope.subquery(subquery.query())?;

            match subquery.kind() {
                SubqueryKind::Exists => Value::Bool(!rows.is_empty()),
                SubqueryKind::NotExists => Value::Bool(rows.is_empty()),
                SubqueryKind::Scalar(ty) => match <[_; 1]>::try_from(rows) {
                    Ok([row]) => first(row)?,
                    Err(rows) if rows.is_empty() => Value::Null(*ty),
                    Err(_) => return Err(MemoryError::ScalarSubqueryRows),
                },
                SubqueryKind::In(tested) | SubqueryKind::NotIn(tested) => {
                    let x = eval(scope, tested)?;
                    let negated = matches!(subquery.kind(), SubqueryKind::NotIn(_));

                    is_in(&x, rows.into_iter().map(first), negated)?
                }
            }
        }
    })
}

/// The value of a subquery's one-column row.
fn first(row: Vec<Value>) -> Result<Value, MemoryError> {
    row.into_iter().next().ok_or(MemoryError::Unsupported(
        "a subquery that selects no column".into(),
    ))
}

fn like(s: &str, pattern: &str) -> Result<bool, MemoryError> {
    rupa_core::sem::like(s, pattern).map_err(MemoryError::Like)
}
