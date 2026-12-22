//! Filters on columns that hold several values: arrays (`Vec<T>`,
//! PostgreSQL's only) and sets of an enum's labels (`EnumSet<E>`, on every
//! engine).
//!
//! Each filter is a DSL call, lowered per dialect when the statement is
//! rendered: PostgreSQL's array operators for an array, and a bitwise `&`
//! over the set's bits for a set, which every engine has.

use super::{Base, Expr, ExprOps, IntoExpr};
use crate::dialect::{Dialect, DialectId};
use crate::error::DslError;
use crate::ir::{DslFnDef, ExprNode};
use crate::scope::{Merge, Merged};
use crate::value::{ScalarColumn, SqlType, Value};

/// A column type that holds several values: an array or a set. Its columns
/// and expressions take the filters of [`CollectionOps`].
#[diagnostic::on_unimplemented(
    message = "`{Self}` holds no several values",
    note = "these filters take an array column (`Vec<T>`) or a set column (`EnumSet<E>`)"
)]
pub trait Collection: ScalarColumn<Base = Self> {
    /// The filter `contains_all`. Not public API.
    #[doc(hidden)]
    const CONTAINS_ALL: &'static DslFnDef;
    /// The filter `overlaps`. Not public API.
    #[doc(hidden)]
    const OVERLAPS: &'static DslFnDef;

    /// The collection that holds nothing.
    fn empty() -> Self;
}

/// An array column type: a [`Collection`] of elements that a filter can
/// look for one by one.
pub trait ArrayColumn: Collection {
    /// The type of one element, without the `Option` of an array whose
    /// elements may be `NULL`.
    type Element: ScalarColumn;
}

/// Filters on array and set columns and expressions. Each is `NULL` for a
/// `NULL` collection, which no filter keeps.
#[allow(
    clippy::wrong_self_convention,
    reason = "builder methods consume their operand, like every other operator"
)]
pub trait CollectionOps: ExprOps {
    /// Whether the array holds `element`: `element = ANY(array)`.
    fn contains<R>(self, element: R) -> Expr<bool, Merged<Self::Scope, R::Scope>>
    where
        Base<Self::Ty>: ArrayColumn,
        R: IntoExpr<<Base<Self::Ty> as ArrayColumn>::Element>,
        Self::Scope: Merge<R::Scope>,
    {
        let element = match <<Base<Self::Ty> as ArrayColumn>::Element>::SQL_TYPE {
            SqlType::Custom(ty) if ty.is_composite() => {
                ExprNode::Cast(Box::new(element.into_node()), SqlType::Custom(ty))
            }
            _ => element.into_node(),
        };

        Expr::dsl(&ARRAY_CONTAINS, vec![self.into_expr_node(), element])
    }

    /// Whether the collection holds every value of `other`.
    fn contains_all<R>(self, other: R) -> Expr<bool, Merged<Self::Scope, R::Scope>>
    where
        Base<Self::Ty>: Collection,
        R: IntoExpr<Base<Self::Ty>>,
        Self::Scope: Merge<R::Scope>,
    {
        collection_call::<Base<Self::Ty>, _>(
            <Base<Self::Ty>>::CONTAINS_ALL,
            self.into_expr_node(),
            other.into_node(),
        )
    }

    /// Whether the collection shares a value with `other`.
    fn overlaps<R>(self, other: R) -> Expr<bool, Merged<Self::Scope, R::Scope>>
    where
        Base<Self::Ty>: Collection,
        R: IntoExpr<Base<Self::Ty>>,
        Self::Scope: Merge<R::Scope>,
    {
        collection_call::<Base<Self::Ty>, _>(
            <Base<Self::Ty>>::OVERLAPS,
            self.into_expr_node(),
            other.into_node(),
        )
    }

    /// Whether the collection holds nothing.
    fn is_empty(self) -> Expr<bool, Self::Scope>
    where
        Base<Self::Ty>: Collection,
    {
        Expr::dsl(
            &IS_EMPTY,
            vec![
                self.into_expr_node(),
                ExprNode::Const(<Base<Self::Ty>>::empty().into_value()),
            ],
        )
    }
}

impl<X: ExprOps> CollectionOps for X {}

/// A call of `def` on `collection` and `other`, with the empty collection
/// of `C` as a constant a set's lowering compares with.
fn collection_call<C: Collection, S>(
    def: &'static DslFnDef,
    collection: ExprNode,
    other: ExprNode,
) -> Expr<bool, S> {
    Expr::dsl(
        def,
        vec![collection, other, ExprNode::Const(C::empty().into_value())],
    )
}

/// `left op right`.
fn raw(op: &'static str, left: ExprNode, right: ExprNode) -> ExprNode {
    ExprNode::RawOp(op, Box::new(left), Box::new(right))
}

/// The arguments of a call of `function`, as `N` nodes.
fn nodes<const N: usize>(
    function: &'static str,
    args: Vec<ExprNode>,
) -> Result<[ExprNode; N], DslError> {
    let got = args.len();

    args.try_into().map_err(|_| DslError::Arity {
        function,
        expected: N,
        got,
    })
}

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
    _ => Err(arity("contains", 2, args)),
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

/// `(set & other) = other`; on MySQL `((set & other) ^ other) = 0`, since
/// it compares a `SET` as a signed integer but a bitwise result as an
/// unsigned one, which differ once the 64th label is in.
#[cfg(feature = "enumset")]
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
#[cfg(feature = "enumset")]
pub(crate) static SET_OVERLAPS: DslFnDef = DslFnDef::new("overlaps", |_, args| {
    let [set, other, empty] = nodes("overlaps", args)?;

    Ok(raw("<>", raw("&", set, other), empty))
})
.with_eval(|args| set_eval("overlaps", args, |set, other| set & other != 0));

/// `collection = empty`: an array or a set without values.
pub(crate) static IS_EMPTY: DslFnDef = DslFnDef::new("is_empty", |_, args| {
    let [collection, empty] = nodes("is_empty", args)?;

    Ok(raw("=", collection, empty))
})
.with_eval(|args| match args {
    [Value::Null(_), _] => Ok(Value::Null(SqlType::Bool)),
    [Value::Array(array), _] => Ok(Value::Bool(array.elements().is_empty())),
    [collection, empty] => Ok(Value::Bool(collection == empty)),
    _ => Err(arity("is_empty", 2, args)),
});

/// The error of a call of `function` with `args` instead of `expected`
/// arguments.
fn arity(function: &'static str, expected: usize, args: &[Value]) -> DslError {
    DslError::Arity {
        function,
        expected,
        got: args.len(),
    }
}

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
        _ => Err(arity(function, 3, args)),
    }
}

/// Evaluates the set filter `function` on its arguments' bits with `test`:
/// `NULL` when either set is.
#[cfg(feature = "enumset")]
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
        _ => Err(arity(function, 3, args)),
    }
}
