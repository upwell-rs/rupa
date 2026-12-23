//! How values compare: order, `IN` and rows.

use std::cmp::Ordering;

use rupa_core::Value;
use rupa_core::ir::{BinOp, ExprNode};

use super::Scope;
use super::node::{eval, from_truth, null_bool};
use crate::MemoryError;
use crate::label::labels;

/// `x [NOT] IN (items..)`: `x = item OR ..`, with the usual `NULL` rules.
pub(super) fn is_in(
    x: &Value,
    items: impl Iterator<Item = Result<Value, MemoryError>>,
    negated: bool,
) -> Result<Value, MemoryError> {
    let mut result = Some(false);

    for item in items {
        let v = item?;
        let eq = if x.is_null() || v.is_null() {
            None
        } else {
            Some(compare(x, &v)? == Ordering::Equal)
        };

        result = match (result, eq) {
            (Some(true), _) | (_, Some(true)) => Some(true),
            (Some(false), Some(false)) => Some(false),
            _ => None,
        };
    }

    Ok(from_truth(if negated {
        result.map(|b| !b)
    } else {
        result
    }))
}

/// A number of any width, as arithmetic compares it.
pub(super) enum Num {
    Int(i128),
    Float(f64),
}

pub(super) fn num(v: &Value) -> Option<Num> {
    Some(match v {
        Value::I16(n) => Num::Int(i128::from(*n)),
        Value::I32(n) => Num::Int(i128::from(*n)),
        Value::I64(n) => Num::Int(i128::from(*n)),
        Value::F32(n) => Num::Float(f64::from(*n)),
        Value::F64(n) => Num::Float(*n),
        _ => return None,
    })
}

/// `left IN (rows..)` over rows: `TRUE` when a row equals `left`, else
/// `NULL` when a `NULL` left one undecided, else `FALSE`.
pub(super) fn row_in(
    scope: &dyn Scope,
    left: &[ExprNode],
    rows: &[Vec<ExprNode>],
) -> Result<Value, MemoryError> {
    let left = left
        .iter()
        .map(|e| eval(scope, e))
        .collect::<Result<Vec<_>, _>>()?;
    let mut result = Some(false);

    for row in rows {
        if row.len() != left.len() {
            return Err(MemoryError::Type(format!(
                "a row of {} values tested against one of {}",
                left.len(),
                row.len()
            )));
        }

        let mut eq = Some(true);

        for (a, e) in left.iter().zip(row) {
            let b = eval(scope, e)?;

            if a.is_null() || b.is_null() {
                eq = eq.and(None);
            } else if compare(a, &b)? != Ordering::Equal {
                eq = Some(false);

                break;
            }
        }

        result = match (result, eq) {
            (Some(true), _) | (_, Some(true)) => Some(true),
            (Some(false), Some(false)) => Some(false),
            _ => None,
        };
    }

    Ok(from_truth(result))
}

/// `(l1, l2, ..) op (r1, r2, ..)`: the first pair that differs decides, and
/// a `NULL` met before one does makes the result `NULL`, as in SQL.
pub(super) fn row_compare(
    scope: &dyn Scope,
    op: BinOp,
    left: &[ExprNode],
    right: &[ExprNode],
) -> Result<Value, MemoryError> {
    if left.len() != right.len() {
        return Err(MemoryError::Type(format!(
            "a row of {} values compared with one of {}",
            left.len(),
            right.len()
        )));
    }

    let mut ord = Ordering::Equal;

    for (l, r) in left.iter().zip(right) {
        let (a, b) = (eval(scope, l)?, eval(scope, r)?);

        if a.is_null() || b.is_null() {
            return Ok(null_bool());
        }

        ord = compare(&a, &b)?;

        if ord != Ordering::Equal {
            break;
        }
    }

    Ok(Value::Bool(match op {
        BinOp::Eq => ord == Ordering::Equal,
        BinOp::Ne => ord != Ordering::Equal,
        BinOp::Lt => ord == Ordering::Less,
        BinOp::Le => ord != Ordering::Greater,
        BinOp::Gt => ord == Ordering::Greater,
        BinOp::Ge => ord != Ordering::Less,
        BinOp::And | BinOp::Or | BinOp::Like => {
            return Err(MemoryError::Type(format!("{op:?} on rows")));
        }
    }))
}

/// Total order between two non-null values of compatible types.
///
/// Postgres orders NaN above all other values; total_cmp does too.
///
/// Byte order, i.e. the "C" collation; see the crate docs.
pub(crate) fn compare(a: &Value, b: &Value) -> Result<Ordering, MemoryError> {
    if let (Some(x), Some(y)) = (num(a), num(b)) {
        return Ok(match (x, y) {
            (Num::Int(x), Num::Int(y)) => x.cmp(&y),
            (x, y) => {
                let f = |n| match n {
                    Num::Int(i) => i as f64,
                    Num::Float(f) => f,
                };
                f(x).total_cmp(&f(y))
            }
        });
    }

    Ok(match (a, b) {
        (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
        (Value::Text(x), Value::Text(y)) => x.cmp(y),
        (Value::Enum(x), Value::Enum(y)) if x.ty() == y.ty() => labels(*x, *y),
        (Value::Set(x), Value::Set(y)) if x.ty() == y.ty() => x.bits().cmp(&y.bits()),
        (Value::Array(x), Value::Array(y)) if x.ty() == y.ty() => {
            elements(x.elements(), y.elements())?
        }
        (Value::Bytes(x), Value::Bytes(y)) => x.cmp(y),
        #[cfg(feature = "uuid")]
        (Value::Uuid(x), Value::Uuid(y)) => x.cmp(y),
        #[cfg(feature = "chrono")]
        (Value::Date(x), Value::Date(y)) => x.cmp(y),
        #[cfg(feature = "chrono")]
        (Value::Time(x), Value::Time(y)) => x.cmp(y),
        #[cfg(feature = "chrono")]
        (Value::Timestamp(x), Value::Timestamp(y)) => x.cmp(y),
        #[cfg(feature = "chrono")]
        (Value::TimestampTz(x), Value::TimestampTz(y)) => x.cmp(y),
        #[cfg(feature = "decimal")]
        (Value::Decimal(x), Value::Decimal(y)) => x.cmp(y),
        (Value::Json(x), Value::Json(y)) if x == y => Ordering::Equal,
        (Value::Json(_), Value::Json(_)) => {
            return Err(MemoryError::Unsupported("ordering of JSON values".into()));
        }
        (a, b) => {
            return Err(MemoryError::Type(format!(
                "cannot compare {a:?} with {b:?}"
            )));
        }
    })
}

/// Compares two arrays element by element, then by length, as PostgreSQL
/// does.
fn elements(x: &[Value], y: &[Value]) -> Result<Ordering, MemoryError> {
    for (a, b) in x.iter().zip(y) {
        let order = sort_cmp(a, b)?;

        if order != Ordering::Equal {
            return Ok(order);
        }
    }

    Ok(x.len().cmp(&y.len()))
}

/// Sort order for ORDER BY: NULLs compare greater than everything, which
/// gives Postgres' defaults (NULLS LAST ascending, NULLS FIRST descending).
pub(crate) fn sort_cmp(a: &Value, b: &Value) -> Result<Ordering, MemoryError> {
    match (a.is_null(), b.is_null()) {
        (true, true) => Ok(Ordering::Equal),
        (true, false) => Ok(Ordering::Greater),
        (false, true) => Ok(Ordering::Less),
        (false, false) => compare(a, b),
    }
}
