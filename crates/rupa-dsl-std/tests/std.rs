//! The built-in DSL functions: their lowerings per dialect, their evaluation
//! and their typed errors.

use std::error::Error;

use rupa_core::dialect::{Dialect, DialectId, DynDialect, MySql, Postgres, Sqlite};
use rupa_core::ir::{ColumnRef, DslCall, ExprNode, FromClause, Select, Statement, TableRef};
use rupa_core::sem::LikeError;
use rupa_core::{DslError, Expr, ExprOps, SqlType, Value, VarChar};
use rupa_dsl_std::*;
use rupa_sql::RenderCache;
use serde_json::json;

fn col<T>(name: &'static str) -> Expr<T> {
    Expr::from_node(ExprNode::Column(ColumnRef::new(name)))
}

/// `SELECT 1 FROM "t" WHERE <e>`.
fn select<T>(e: Expr<T>) -> Statement {
    Statement::Select(Select {
        from: FromClause::Table(TableRef::new("t")),
        projection: vec![],
        filter: Some(e.into_node()),
        group_by: Vec::new(),
        having: None,
        order_by: vec![],
        limit: None,
        offset: None,
    })
}

/// `SELECT 1 FROM "t" WHERE <e>`, rendered for `dialect`, with its params.
fn rendered<T>(e: Expr<T>, dialect: &dyn Dialect) -> String {
    let r = rupa_sql::render(&select(e), dialect).unwrap();
    let params: Vec<String> = r.params.iter().map(|p| format!("{p:?}")).collect();
    format!("{}  -- {}", r.sql, params.join(", "))
}

/// `SELECT 1 FROM "t" WHERE <e>`, rendered for Postgres, with its params.
fn pg<T>(e: Expr<T>) -> String {
    rendered(e, &Postgres)
}

const SQL_DIALECTS: [&dyn Dialect; 3] = [&Postgres, &MySql, &Sqlite];

#[test]
fn postgres_lowerings() {
    let out = [
        pg(ilike(col::<String>("email"), "%@x")),
        pg(json_contains(
            col::<serde_json::Value>("prefs"),
            json!({"beta": true}),
        )),
        pg(json_has_key(col::<serde_json::Value>("prefs"), "theme")),
        pg(lower(col::<String>("email"))),
        pg(upper(lower(col::<String>("email")))),
    ];
    insta::assert_snapshot!(out.join(
        "
"
    ));
}

/// The SQL of the text functions on every SQL dialect, pinned so that
/// retyping them never changes what they render.
#[test]
fn text_function_sql_is_pinned_on_every_dialect() {
    let out: Vec<String> = SQL_DIALECTS
        .iter()
        .flat_map(|dialect| {
            [
                rendered(lower(col::<String>("email")), *dialect),
                rendered(upper(lower(col::<String>("email"))), *dialect),
                rendered(lower(col::<String>("email")).eq("ada"), *dialect),
                rendered(upper("Ada").eq(col::<String>("email")), *dialect),
            ]
        })
        .collect();

    insta::assert_snapshot!(out.join("\n"));
}

/// A text function call is one DSL node of the function's single
/// definition over its argument, whatever the argument's text type.
#[test]
fn text_function_calls_build_one_dsl_node_of_their_definition() {
    let email = || ExprNode::Column(ColumnRef::new("email"));
    let call = |def, args| ExprNode::Dsl(DslCall { def, args });

    assert_eq!(
        lower(col::<String>("email")).into_node(),
        call(lower::__rupa_def(), vec![email()])
    );
    assert_eq!(
        upper(lower(col::<String>("email"))).into_node(),
        call(
            upper::__rupa_def(),
            vec![call(lower::__rupa_def(), vec![email()])]
        )
    );
}

/// The statement cache shapes a text function call by its lowering, whose
/// function name is a static token of the definition: every call of the
/// function, built anywhere, shares one cached statement per dialect.
#[test]
fn text_function_calls_share_one_cache_shape() {
    for dialect in SQL_DIALECTS {
        let cache = RenderCache::new(8);

        let first = cache
            .render(&select(lower(col::<String>("email")).eq("ada")), dialect)
            .expect("renders");
        let second = cache
            .render(&select(lower(col::<String>("email")).eq("bob")), dialect)
            .expect("renders");

        assert_eq!(first.sql, second.sql, "{:?}", dialect.id());
        assert_eq!(second.params, [Value::Text("bob".into())]);
        assert_eq!(
            cache.stats().hits,
            1,
            "{:?} {:?}",
            dialect.id(),
            cache.stats()
        );
        assert_eq!(cache.stats().entries, 1, "{:?}", dialect.id());
    }
}

/// `lower` and `upper` give back the text type they are given, and a
/// bounded result stays comparable and orderable.
#[test]
fn text_functions_keep_their_input_text_type() {
    let lowered: Expr<VarChar<64>> = lower(col::<VarChar<64>>("nick"));
    let raised: Expr<VarChar<64>> = upper(lowered.clone());
    let unbounded: Expr<String> = lower(col::<String>("email"));
    let nullable: Expr<String> = upper(col::<Option<String>>("email"));

    assert_eq!(
        rendered(raised.eq("ADA"), &MySql),
        "SELECT 1 FROM `t` WHERE upper(lower(`nick`)) = ?  -- Text(\"ADA\")"
    );
    assert_eq!(
        lowered.asc().ir().expr,
        lower(col::<String>("nick")).into_node()
    );
    assert_eq!(
        unbounded.into_node(),
        lower(col::<String>("email")).into_node()
    );
    assert_eq!(
        nullable.into_node(),
        upper(col::<String>("email")).into_node()
    );
}

/// A call over bounded text is the same definition's call as one over
/// unbounded text, and shares its cached statement.
#[test]
fn bounded_and_unbounded_calls_share_one_cache_shape() {
    for dialect in SQL_DIALECTS {
        let cache = RenderCache::new(8);

        cache
            .render(&select(lower(col::<String>("email")).eq("ada")), dialect)
            .expect("renders");
        cache
            .render(
                &select(lower(col::<VarChar<120>>("email")).eq("bob")),
                dialect,
            )
            .expect("renders");

        assert_eq!(
            cache.stats().hits,
            1,
            "{:?} {:?}",
            dialect.id(),
            cache.stats()
        );
        assert_eq!(cache.stats().entries, 1, "{:?}", dialect.id());
    }
}

fn lowered(e: &Expr<bool>, dialect: DialectId) -> Result<ExprNode, DslError> {
    match e.node() {
        ExprNode::Dsl(call) => call.lower(&DynDialect::new(dialect)),
        _ => unreachable!(),
    }
}

#[test]
fn ilike_branches_per_dialect_at_runtime() {
    let e = ilike(col::<String>("email"), "%@x");
    assert!(matches!(
        lowered(&e, DialectId::Postgres),
        Ok(ExprNode::RawOp("ILIKE", ..))
    ));
    for d in [DialectId::MySql, DialectId::Sqlite] {
        assert!(
            matches!(
                lowered(&e, d),
                Ok(ExprNode::Binary(rupa_core::ir::BinOp::Like, ..))
            ),
            "{d:?}"
        );
    }

    assert!(matches!(
        lowered(&e, DialectId::Memory),
        Err(DslError::Unsupported {
            function: "ilike",
            dialect: DialectId::Memory
        })
    ));
}

#[test]
fn static_gate_is_rechecked_when_lowering() {
    let e = json_contains(col::<serde_json::Value>("prefs"), json!({}));
    // Sqlite does not declare JsonContainment: refused before the body runs.
    assert!(matches!(
        lowered(&e, DialectId::Sqlite),
        Err(DslError::Unsupported {
            function: "json_contains",
            dialect: DialectId::Sqlite
        })
    ));
}

#[test]
fn evals() {
    let e = ilike(col::<String>("email"), "x");
    assert_eq!(
        eval_node(
            &e,
            &[Value::Text("Ada@X".into()), Value::Text("%@x".into())]
        )
        .unwrap(),
        Value::Bool(true)
    );
    assert_eq!(
        eval_node(
            &e,
            &[
                Value::Null(rupa_core::SqlType::Text),
                Value::Text("%".into())
            ]
        )
        .unwrap(),
        Value::Null(rupa_core::SqlType::Bool)
    );
    let c = json_contains(col::<serde_json::Value>("p"), json!({}));
    assert_eq!(
        eval_node(
            &c,
            &[
                Value::Json(json!({"a": [1, 2]})),
                Value::Json(json!({"a": [2]}))
            ]
        )
        .unwrap(),
        Value::Bool(true)
    );
    let k = json_has_key(col::<serde_json::Value>("p"), "a");
    assert_eq!(
        eval_node(
            &k,
            &[Value::Json(json!({"a": null})), Value::Text("a".into())]
        )
        .unwrap(),
        Value::Bool(true)
    );
    assert_eq!(
        eval_node(&k, &[Value::Json(json!([1])), Value::Text("a".into())]).unwrap(),
        Value::Bool(false)
    );
}

fn eval_node<T>(e: &Expr<T>, args: &[Value]) -> Result<Value, DslError> {
    match e.node() {
        ExprNode::Dsl(call) => (call.def.eval.expect("has eval"))(args),
        _ => unreachable!(),
    }
}

#[test]
fn a_wrong_argument_type_is_typed_and_hides_the_value() {
    let e = lower(col::<String>("email"));

    let error = eval_node(&e, &[Value::I64(424242)]).expect_err("an integer is not text");

    assert!(matches!(
        error,
        DslError::Argument {
            function: "lower",
            index: 0,
            expected: SqlType::Text,
            got: SqlType::I64,
        }
    ));
    assert_eq!(
        error.to_string(),
        "`lower` expects Text as argument 1, got I64"
    );
    assert!(!error.to_string().contains("424242"));
}

#[test]
fn a_json_function_names_the_argument_that_has_the_wrong_type() {
    let k = json_has_key(col::<serde_json::Value>("p"), "a");

    let error = eval_node(&k, &[Value::Json(json!({})), Value::I64(7)]).expect_err("wrong key");

    assert!(matches!(
        error,
        DslError::Argument {
            function: "json_has_key",
            index: 1,
            expected: SqlType::Text,
            got: SqlType::I64,
        }
    ));
}

#[test]
fn a_like_pattern_ending_in_an_escape_keeps_its_cause() {
    let e = ilike(col::<String>("email"), "x");

    let error = eval_node(&e, &[Value::Text("a".into()), Value::Text("a\\".into())])
        .expect_err("the pattern ends in an escape");

    assert!(matches!(
        error,
        DslError::Eval {
            function: "ilike",
            ..
        }
    ));
    assert_eq!(
        error
            .source()
            .and_then(|s| s.downcast_ref::<LikeError>())
            .copied(),
        Some(LikeError::TrailingEscape)
    );
}

fn text_col() -> Expr<String> {
    col::<String>("email")
}

fn json_col() -> Expr<serde_json::Value> {
    col::<serde_json::Value>("prefs")
}

#[test]
fn a_wrong_argument_count_is_an_arity_error_and_does_not_panic() {
    let text = Value::Text("a".into());
    let json = Value::Json(json!({}));
    let lower_e = lower(text_col());
    let upper_e = upper(text_col());
    let ilike_e = ilike(text_col(), "x");
    let contains_e = json_contains(json_col(), json!({}));
    let has_key_e = json_has_key(json_col(), "a");
    let cases = [
        ("lower", eval_node(&lower_e, &[]), 0, 1),
        (
            "lower",
            eval_node(&lower_e, &[text.clone(), text.clone()]),
            2,
            1,
        ),
        ("upper", eval_node(&upper_e, &[]), 0, 1),
        (
            "ilike",
            eval_node(&ilike_e, std::slice::from_ref(&text)),
            1,
            2,
        ),
        (
            "json_contains",
            eval_node(&contains_e, std::slice::from_ref(&json)),
            1,
            2,
        ),
        (
            "json_has_key",
            eval_node(&has_key_e, std::slice::from_ref(&json)),
            1,
            2,
        ),
        (
            "json_has_key",
            eval_node(&has_key_e, &[json.clone(), text.clone(), text.clone()]),
            3,
            2,
        ),
    ];

    for (name, result, got, expected) in cases {
        let error = result.expect_err(name);

        assert!(
            matches!(
                error,
                DslError::Arity { function, expected: e, got: g }
                    if function == name && e == expected && g == got
            ),
            "{name}: {error:?}"
        );
    }
}

#[test]
fn json_has_key_names_the_document_when_it_has_the_wrong_type() {
    let k = json_has_key(json_col(), "a");

    let error = eval_node(&k, &[Value::I64(7), Value::Text("a".into())]).expect_err("wrong doc");

    assert!(matches!(
        error,
        DslError::Argument {
            function: "json_has_key",
            index: 0,
            expected: SqlType::Json,
            got: SqlType::I64,
        }
    ));
}

#[test]
fn json_contains_names_the_argument_that_has_the_wrong_type() {
    let c = json_contains(json_col(), json!({}));

    let first = eval_node(&c, &[Value::I64(7), Value::Json(json!({}))]).expect_err("wrong doc");
    let second =
        eval_node(&c, &[Value::Json(json!({})), Value::Text("x".into())]).expect_err("wrong part");

    assert!(matches!(
        first,
        DslError::Argument {
            function: "json_contains",
            index: 0,
            expected: SqlType::Json,
            got: SqlType::I64,
        }
    ));
    assert!(matches!(
        second,
        DslError::Argument {
            function: "json_contains",
            index: 1,
            expected: SqlType::Json,
            got: SqlType::Text,
        }
    ));
}
