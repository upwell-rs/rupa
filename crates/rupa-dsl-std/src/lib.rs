//! Built-in DSL functions, written with the same `#[dsl::function]` macro
//! available to users. Nothing here is special-cased in the grammar or core.
//!
//! | function | gating | Postgres | memory backend |
//! |---|---|---|---|
//! | [`ilike()`] | runtime (per dialect) | `a ILIKE b` | `eval` |
//! | [`lower()`], [`upper()`] | none (standard SQL) | `lower(a)` | `eval` |
//! | [`json_contains()`] | static: `JsonContainment` | `a @> b` (MySQL `JSON_CONTAINS`) | `eval` |
//! | [`json_has_key()`] | static: `JsonPath` | `jsonb_exists(a, k)` (MySQL `JSON_CONTAINS_PATH`, SQLite `json_type`) | `eval` |
//!
//! Every function takes and returns expressions; arguments that carry data
//! are bound parameters.
//!
//! [`lower()`] and [`upper()`] give back the [`Text`] type they are given:
//! `lower` of a `VarChar<64>` column is an `Expr<VarChar<64>>`, so MySQL can
//! index it, and `lower` of a `String` stays an `Expr<String>`. The length is
//! the bound MySQL derives for the result: SQL `lower` and `upper` map case
//! one character at a time on MySQL, on PostgreSQL with libc collations and
//! on SQLite (ASCII only). A full Unicode mapping (PostgreSQL ICU, the memory
//! backend) can lengthen text (`ß` to `SS`); such a result fails to decode
//! into a `VarChar<N>` rather than being cut.

#![warn(missing_docs)]

use rupa_core::sem;
use rupa_core::{Dialect, DialectId, DslError, Expr, ExprOps, SqlType, Text, Value};
use rupa_macros::function;

type Json = serde_json::Value;

fn arity<'a, const N: usize>(
    function: &'static str,
    args: &'a [Value],
) -> Result<&'a [Value; N], DslError> {
    <&[Value; N]>::try_from(args).map_err(|_| DslError::Arity {
        function,
        expected: N,
        got: args.len(),
    })
}

fn typed_args<'a, const N: usize, T>(
    function: &'static str,
    args: &'a [Value],
    expected: SqlType,
    pick: fn(&'a Value) -> Option<T>,
) -> Result<Option<[T; N]>, DslError> {
    let args = arity::<N>(function, args)?;
    let mut out = Vec::with_capacity(N);

    for (index, v) in args.iter().enumerate() {
        match (pick(v), v) {
            (Some(t), _) => out.push(t),
            (None, Value::Null(_)) => return Ok(None),
            (None, other) => return Err(DslError::argument(function, index, expected, other)),
        }
    }

    out.try_into()
        .map(Some)
        .map_err(|v: Vec<T>| DslError::Arity {
            function,
            expected: N,
            got: v.len(),
        })
}

fn text_args<'a, const N: usize>(
    function: &'static str,
    args: &'a [Value],
) -> Result<Option<[&'a str; N]>, DslError> {
    typed_args(function, args, SqlType::Text, |v| match v {
        Value::Text(s) => Some(s.as_str()),
        _ => None,
    })
}

// ---------------------------------------------------------------------------
// Text
// ---------------------------------------------------------------------------

/// Case-insensitive `LIKE`. Runtime-checked: Postgres has `ILIKE`; MySQL and
/// SQLite get `LOWER(a) LIKE LOWER(b)`; other dialects are an error at render.
#[function(crate = ::rupa_core, eval = eval_ilike)]
pub fn ilike(
    dialect: &dyn Dialect,
    s: Expr<String>,
    pattern: Expr<String>,
) -> Result<Expr<bool>, DslError> {
    match dialect.id() {
        DialectId::Postgres => Ok(Expr::raw_op("ILIKE", s, pattern)),
        // A `LIKE` node (not a raw operator), so dialect-specific LIKE
        // handling such as SQLite's `ESCAPE` clause applies.
        DialectId::MySql | DialectId::Sqlite => {
            Ok(Expr::<String>::call("LOWER", [s]).like(Expr::<String>::call("LOWER", [pattern])))
        }
        other => Err(DslError::unsupported("ilike", other)),
    }
}

fn eval_ilike(args: &[Value]) -> Result<Value, DslError> {
    Ok(match text_args("ilike", args)? {
        Some([s, pattern]) => Value::Bool(
            sem::like(&s.to_lowercase(), &pattern.to_lowercase())
                .map_err(|e| DslError::eval("ilike", e))?,
        ),
        None => Value::Null(SqlType::Bool),
    })
}

/// `lower(s)`: standard SQL, available on every dialect. Gives back the text
/// type it is given (`VarChar<N>` stays `VarChar<N>`).
#[function(crate = ::rupa_core, eval = eval_lower)]
pub fn lower<T: Text = String>(s: Expr<T>) -> Expr<T> {
    Expr::call("lower", [s])
}

fn eval_lower(args: &[Value]) -> Result<Value, DslError> {
    Ok(match text_args("lower", args)? {
        Some([s]) => Value::Text(s.to_lowercase()),
        None => Value::Null(SqlType::Text),
    })
}

/// `upper(s)`: standard SQL, available on every dialect. Gives back the text
/// type it is given (`VarChar<N>` stays `VarChar<N>`).
#[function(crate = ::rupa_core, eval = eval_upper)]
pub fn upper<T: Text = String>(s: Expr<T>) -> Expr<T> {
    Expr::call("upper", [s])
}

fn eval_upper(args: &[Value]) -> Result<Value, DslError> {
    Ok(match text_args("upper", args)? {
        Some([s]) => Value::Text(s.to_uppercase()),
        None => Value::Null(SqlType::Text),
    })
}

// ---------------------------------------------------------------------------
// JSON
// ---------------------------------------------------------------------------

fn json_args<'a, const N: usize>(
    function: &'static str,
    args: &'a [Value],
) -> Result<Option<[&'a Json; N]>, DslError> {
    typed_args(function, args, SqlType::Json, |v| match v {
        Value::Json(j) => Some(j),
        _ => None,
    })
}

/// Whether JSON `doc` contains `part` (Postgres `jsonb @>`). Statically gated:
/// using it in a repository over a dialect without `JsonContainment` does
/// not compile.
#[function(crate = ::rupa_core, requires = JsonContainment, eval = eval_json_contains)]
pub fn json_contains(
    dialect: &dyn Dialect,
    doc: Expr<Json>,
    part: Expr<Json>,
) -> Result<Expr<bool>, DslError> {
    match dialect.id() {
        DialectId::Postgres => Ok(Expr::raw_op("@>", doc, part)),
        DialectId::MySql => Ok(Expr::call("JSON_CONTAINS", [doc, part])),
        other => Err(DslError::unsupported("json_contains", other)),
    }
}

fn eval_json_contains(args: &[Value]) -> Result<Value, DslError> {
    Ok(match json_args("json_contains", args)? {
        Some([doc, part]) => Value::Bool(sem::json_contains(doc, part)),
        None => Value::Null(SqlType::Bool),
    })
}

/// Whether JSON object `doc` has top-level key `key`. Statically gated on
/// `JsonPath`. On MySQL and SQLite the key goes into a JSON path, so keys
/// containing `"` are not supported there.
#[function(crate = ::rupa_core, requires = JsonPath, eval = eval_json_has_key)]
pub fn json_has_key(
    dialect: &dyn Dialect,
    doc: Expr<Json>,
    key: Expr<String>,
) -> Result<Expr<bool>, DslError> {
    let text = |s: &str| Expr::<String>::constant(s.to_owned());
    let any = |e: Expr<Json>| Expr::<String>::from_node(e.into_node());
    match dialect.id() {
        DialectId::Postgres => Ok(Expr::call("jsonb_exists", [any(doc), key])),
        DialectId::MySql => {
            let path = Expr::<String>::call("CONCAT", [text("$.\""), key, text("\"")]);
            Ok(Expr::call(
                "JSON_CONTAINS_PATH",
                [any(doc), text("one"), path],
            ))
        }
        DialectId::Sqlite => {
            let path = Expr::<String>::raw_op(
                "||",
                Expr::<String>::raw_op("||", text("$.\""), key),
                text("\""),
            );
            Ok(Expr::<Option<String>>::call("json_type", [any(doc), path]).is_not_null())
        }
        other => Err(DslError::unsupported("json_has_key", other)),
    }
}

fn eval_json_has_key(args: &[Value]) -> Result<Value, DslError> {
    Ok(match arity::<2>("json_has_key", args)? {
        [Value::Null(_), _] | [_, Value::Null(_)] => Value::Null(SqlType::Bool),
        [Value::Json(doc), Value::Text(key)] => {
            Value::Bool(doc.as_object().is_some_and(|o| o.contains_key(key)))
        }
        [Value::Json(_), other] => {
            return Err(DslError::argument("json_has_key", 1, SqlType::Text, other));
        }
        [other, _] => {
            return Err(DslError::argument("json_has_key", 0, SqlType::Json, other));
        }
    })
}
