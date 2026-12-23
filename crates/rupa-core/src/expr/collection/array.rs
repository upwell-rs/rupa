//! The filters of an array column, lowered to PostgreSQL's array operators.

use super::lowering::{nodes, raw};
use crate::dialect::{Dialect, DialectId};
use crate::error::DslError;
use crate::ir::{DslFnDef, ExprNode};
use crate::value::{SqlType, Value};

/// The arguments of a call of an array filter, on PostgreSQL only.
fn array_nodes<const N: usize>(
    function: &'static str,
    dialect: &dyn Dialect,
    args: Vec<ExprNode>,
) -> Result<[ExprNode; N], DslError> {
    match dialect.id() {
        DialectId::Postgres => nodes(function, args),
        other => Err(DslError::unsupported(function, other)),
    }
}

/// `element = ANY(array)`.
pub(crate) static ARRAY_CONTAINS: DslFnDef = DslFnDef::new("contains", |dialect, args| {
    let [array, element] = array_nodes("contains", dialect, args)?;

    Ok(raw("=", element, ExprNode::Call("ANY", vec![array])))
})
.with_eval(|args| match args {
    [Value::Array(array), element] if !element.is_null() => Ok(any(array.elements(), element)),
    [_, _] => Ok(Value::Null(SqlType::Bool)),
    _ => Err(DslError::arity("contains", 2, args.len())),
});

/// `element = ANY(elements)` for an `element` that is not `NULL`: true when
/// an element equals it, else `NULL` when an element is `NULL`, else false.
fn any(elements: &[Value], element: &Value) -> Value {
    match elements.contains(element) {
        true => Value::Bool(true),
        false if elements.iter().any(Value::is_null) => Value::Null(SqlType::Bool),
        false => Value::Bool(false),
    }
}

/// Whether `elements` holds `element` as `@>` and `&&` match: a `NULL`
/// matches nothing, not even a `NULL`.
fn holds(elements: &[Value], element: &Value) -> bool {
    !element.is_null() && elements.contains(element)
}

/// `array @> other`.
pub(crate) static ARRAY_CONTAINS_ALL: DslFnDef = DslFnDef::new("contains_all", |dialect, args| {
    let [array, other, _] = array_nodes("contains_all", dialect, args)?;

    Ok(raw("@>", array, other))
})
.with_eval(|args| {
    array_eval("contains_all", args, |array, other| {
        other.iter().all(|value| holds(array, value))
    })
});

/// `array && other`.
pub(crate) static ARRAY_OVERLAPS: DslFnDef = DslFnDef::new("overlaps", |dialect, args| {
    let [array, other, _] = array_nodes("overlaps", dialect, args)?;

    Ok(raw("&&", array, other))
})
.with_eval(|args| {
    array_eval("overlaps", args, |array, other| {
        other.iter().any(|value| holds(array, value))
    })
});

/// Evaluates the array filter `function` on its arguments with `test`:
/// `NULL` when either array is.
fn array_eval(
    function: &'static str,
    args: &[Value],
    test: fn(&[Value], &[Value]) -> bool,
) -> Result<Value, DslError> {
    match args {
        [Value::Array(array), Value::Array(other), _] => {
            Ok(Value::Bool(test(array.elements(), other.elements())))
        }
        [Value::Null(_), _, _] | [_, Value::Null(_), _] => Ok(Value::Null(SqlType::Bool)),
        [Value::Array(_), other, _] => {
            Err(DslError::argument(function, 1, other.sql_type(), other))
        }
        [other, _, _] => Err(DslError::argument(function, 0, other.sql_type(), other)),
        _ => Err(DslError::arity(function, 3, args.len())),
    }
}
