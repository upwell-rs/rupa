//! The filters of a set column: a bitwise `&` over its bits.

use super::lowering::{nodes, raw};
use crate::dialect::DialectId;
use crate::error::DslError;
use crate::ir::DslFnDef;
use crate::value::{SqlType, Value};

/// `(set & other) = other`; on MySQL `((set & other) ^ other) = 0`, since
/// it compares a `SET` as a signed integer but a bitwise result as an
/// unsigned one, which differ once the 64th label is in.
pub(crate) static SET_CONTAINS_ALL: DslFnDef = DslFnDef::new("contains_all", |dialect, args| {
    let [set, other, empty] = nodes("contains_all", args)?;
    let shared = raw("&", set, other.clone());

    Ok(match dialect.id() {
        DialectId::MySql => raw("=", raw("^", shared, other), empty),
        _ => raw("=", shared, other),
    })
})
.with_eval(|args| set_eval("contains_all", args, |set, other| set & other == other));

/// `(set & other) <> empty`.
pub(crate) static SET_OVERLAPS: DslFnDef = DslFnDef::new("overlaps", |_, args| {
    let [set, other, empty] = nodes("overlaps", args)?;

    Ok(raw("<>", raw("&", set, other), empty))
})
.with_eval(|args| set_eval("overlaps", args, |set, other| set & other != 0));

/// Evaluates the set filter `function` on its arguments' bits with `test`:
/// `NULL` when either set is.
fn set_eval(
    function: &'static str,
    args: &[Value],
    test: fn(u64, u64) -> bool,
) -> Result<Value, DslError> {
    match args {
        [Value::Set(set), Value::Set(other), _] => Ok(Value::Bool(test(set.bits(), other.bits()))),
        [Value::Null(_), _, _] | [_, Value::Null(_), _] => Ok(Value::Null(SqlType::Bool)),
        [Value::Set(_), other, _] => Err(DslError::argument(function, 1, other.sql_type(), other)),
        [other, _, _] => Err(DslError::argument(function, 0, other.sql_type(), other)),
        _ => Err(DslError::arity(function, 3, args.len())),
    }
}
