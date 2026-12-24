//! What the lowerings of the array and set filters share, and `is_empty`,
//! which is both's.

use crate::error::DslError;
use crate::ir::{DslFnDef, ExprNode};
use crate::value::{SqlType, Value};

/// `left op right`.
pub(super) fn raw(op: &'static str, left: ExprNode, right: ExprNode) -> ExprNode {
    ExprNode::RawOp(op, Box::new(left), Box::new(right))
}

/// The arguments of a call of `function`, as `N` nodes.
pub(super) fn nodes<const N: usize>(
    function: &'static str,
    args: Vec<ExprNode>,
) -> Result<[ExprNode; N], DslError> {
    let got = args.len();

    args.try_into()
        .map_err(|_| DslError::arity(function, N, got))
}

/// `collection = empty`: an array or a set without values.
pub(crate) static IS_EMPTY: DslFnDef = DslFnDef::new("is_empty", |_, args| {
    let [collection, empty] = nodes("is_empty", args)?;

    Ok(raw("=", collection, empty))
})
.with_eval(|args| match args {
    [Value::Null(_), _] => Ok(Value::Null(SqlType::Bool)),
    [Value::Array(array), _] => Ok(Value::Bool(array.elements().is_empty())),
    [collection, empty] => Ok(Value::Bool(collection == empty)),
    _ => Err(DslError::arity("is_empty", 2, args.len())),
});
