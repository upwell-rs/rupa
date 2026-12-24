//! Expression evaluation with SQL semantics: three-valued logic (`NULL` is
//! "unknown"), Postgres' NULL ordering, and Postgres-compatible LIKE and casts.

use std::cmp::Ordering;

use rupa_core::ir::{
    Aggregate, BinOp, ColumnRef, ExprNode, PathSeg, Statement, SubqueryKind, UnOp,
};
use rupa_core::{ConflictError, SqlType, Value};

use crate::MemoryError;
use crate::label::labels;

/// Resolves column references against the row being evaluated.
pub(crate) trait Scope {
    fn column(&self, col: ColumnRef) -> Result<Value, MemoryError>;

    /// The value an upsert proposed for `column`; only an upsert's update
    /// has one.
    fn excluded(&self, column: &'static str) -> Result<Value, MemoryError> {
        Err(ConflictError::ExcludedOutsideUpsert { column }.into())
    }

    /// The value of `aggregate`; only a select's row or group has one
    /// ([`UnitScope`](crate::group::UnitScope)), and the source check
    /// refuses an aggregate anywhere else.
    fn aggregate(&self, aggregate: &Aggregate) -> Result<Value, MemoryError> {
        Err(MemoryError::Unsupported(format!(
            "`{}` outside a select's projection, HAVING or ordering",
            aggregate.function.name()
        )))
    }

    /// The rows `query`, a subquery's statement, yields against the store;
    /// only the scope of a statement's rows has a store.
    fn subquery(&self, query: &Statement) -> Result<Vec<Vec<Value>>, MemoryError> {
        let _ = query;

        Err(MemoryError::Unsupported(
            "a subquery outside a statement's rows (a limit, an offset or inserted values)".into(),
        ))
    }
}

fn null_bool() -> Value {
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

fn from_truth(t: Option<bool>) -> Value {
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

/// `x [NOT] IN (items..)`: `x = item OR ..`, with the usual `NULL` rules.
fn is_in(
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

enum Num {
    Int(i128),
    Float(f64),
}

fn num(v: &Value) -> Option<Num> {
    Some(match v {
        Value::I16(n) => Num::Int(i128::from(*n)),
        Value::I32(n) => Num::Int(i128::from(*n)),
        Value::I64(n) => Num::Int(i128::from(*n)),
        Value::F32(n) => Num::Float(f64::from(*n)),
        Value::F64(n) => Num::Float(*n),
        _ => return None,
    })
}

/// Total order between two non-null values of compatible types.
///
/// Postgres orders NaN above all other values; total_cmp does too.
///
/// Byte order, i.e. the "C" collation; see the crate docs.
/// `(l1, l2, ..) op (r1, r2, ..)`: the first pair that differs decides, and
/// a `NULL` met before one does makes the result `NULL`, as in SQL.
/// `left IN (rows..)` over rows: `TRUE` when a row equals `left`, else
/// `NULL` when a `NULL` left one undecided, else `FALSE`.
fn row_in(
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

fn row_compare(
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

fn like(s: &str, pattern: &str) -> Result<bool, MemoryError> {
    rupa_core::sem::like(s, pattern).map_err(MemoryError::Like)
}

/// `->` / `->>`: a missing key or index, or a path through a non-container,
/// is SQL NULL. With `->>`, JSON `null` is SQL NULL too.
///
/// Numbers and booleans print the same in serde_json and Postgres.
/// Objects and arrays do not (jsonb normalizes key order and spacing).
fn json_path(value: Value, path: &[PathSeg], as_text: bool) -> Result<Value, MemoryError> {
    let null = Value::Null(if as_text {
        SqlType::Text
    } else {
        SqlType::Json
    });
    let mut cur = match value {
        Value::Json(j) => j,
        Value::Null(_) => return Ok(null),
        other => {
            return Err(MemoryError::Type(format!(
                "JSON path on non-JSON value {other:?}"
            )));
        }
    };
    for seg in path {
        let next = match (seg, &mut cur) {
            (PathSeg::Key(k), serde_json::Value::Object(m)) => m.remove(*k),
            (PathSeg::Index(i), serde_json::Value::Array(a)) => {
                let i = *i as usize;
                (i < a.len()).then(|| a.swap_remove(i))
            }
            _ => None,
        };
        match next {
            Some(v) => cur = v,
            None => return Ok(null),
        }
    }

    Ok(match (as_text, cur) {
        (false, j) => Value::Json(j),
        (true, serde_json::Value::Null) => null,
        (true, serde_json::Value::String(s)) => Value::Text(s),
        (true, j @ (serde_json::Value::Number(_) | serde_json::Value::Bool(_))) => {
            Value::Text(j.to_string())
        }
        (true, _) => {
            return Err(MemoryError::Unsupported(
                "->> on a JSON object or array".into(),
            ));
        }
    })
}

/// Text kept to its first `len` characters, as PostgreSQL's cast to
/// `varchar(len)` keeps it. Text that fits is returned as it is.
fn varchar_cast(v: Value, len: u32) -> Result<Value, MemoryError> {
    match v {
        Value::Text(mut text) => {
            if let Some((end, _)) = text.char_indices().nth(len as usize) {
                text.truncate(end);
            }

            Ok(Value::Text(text))
        }
        Value::Null(_) => Ok(Value::Null(SqlType::Text)),
        other => Err(MemoryError::Type(format!(
            "cannot cast {other:?} to text of at most {len} characters"
        ))),
    }
}

fn cast(v: Value, ty: SqlType) -> Result<Value, MemoryError> {
    let fail = |v: &Value| MemoryError::Type(format!("cannot cast {v:?} to {ty:?}"));
    if v.is_null() {
        return Ok(Value::Null(ty));
    }

    let v = match v {
        Value::Array(array) if SqlType::Custom(array.ty()) == ty => {
            return Ok(Value::Array(array));
        }
        v => v,
    };

    let int = |v: &Value| -> Option<i128> {
        match num(v)? {
            Num::Int(i) => Some(i),
            Num::Float(_) => None,
        }
    };
    let text = match &v {
        Value::Text(s) => Some(s.trim()),
        _ => None,
    };
    let out = match ty {
        SqlType::Bool => match (&v, text) {
            (Value::Bool(b), _) => Some(Value::Bool(*b)),
            (_, Some(t)) => match t.to_ascii_lowercase().as_str() {
                "t" | "true" | "y" | "yes" | "on" | "1" => Some(Value::Bool(true)),
                "f" | "false" | "n" | "no" | "off" | "0" => Some(Value::Bool(false)),
                _ => None,
            },
            _ => None,
        },
        SqlType::I16 => text
            .and_then(|t| t.parse().ok())
            .or_else(|| int(&v)?.try_into().ok())
            .map(Value::I16),
        SqlType::I32 => text
            .and_then(|t| t.parse().ok())
            .or_else(|| int(&v)?.try_into().ok())
            .map(Value::I32),
        SqlType::I64 => text
            .and_then(|t| t.parse().ok())
            .or_else(|| int(&v)?.try_into().ok())
            .map(Value::I64),
        SqlType::F64 => text
            .and_then(|t| t.parse().ok())
            .or(match num(&v) {
                Some(Num::Int(i)) => Some(i as f64),
                Some(Num::Float(f)) => Some(f),
                None => None,
            })
            .map(Value::F64),
        SqlType::Text => match &v {
            Value::Text(s) => Some(Value::Text(s.clone())),
            Value::Bool(b) => Some(Value::Text(b.to_string())),
            other => int(other).map(|i| Value::Text(i.to_string())),
        },
        SqlType::Custom(ty) => match &v {
            Value::Enum(label) if label.ty() == ty => Some(Value::Enum(*label)),
            Value::Set(set) if set.ty() == ty => Some(Value::Set(*set)),
            Value::Text(label) => Some(ty.read_text(label)),
            _ => None,
        },
        SqlType::Json => match (&v, text) {
            (Value::Json(j), _) => Some(Value::Json(j.clone())),
            (_, Some(t)) => serde_json::from_str(t).ok().map(Value::Json),
            _ => None,
        },
        #[cfg(feature = "uuid")]
        SqlType::Uuid => text.and_then(|t| t.parse().ok()).map(Value::Uuid),
        #[cfg(feature = "decimal")]
        SqlType::Decimal => match &v {
            Value::Decimal(d) => Some(Value::Decimal(*d)),
            other => text
                .and_then(|t| rupa_core::decimal::parse_digits(t).ok())
                .or_else(|| {
                    rupa_core::decimal::rust_decimal::Decimal::try_from_i128_with_scale(
                        int(other)?,
                        0,
                    )
                    .ok()
                })
                .map(Value::Decimal),
        },
        _ => return Err(MemoryError::Unsupported(format!("cast to {ty:?}"))),
    };
    out.ok_or_else(|| fail(&v))
}

#[cfg(test)]
mod tests;
