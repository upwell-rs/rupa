//! Evaluation of the built-in DSL functions and their typed errors.

use std::error::Error;

use rupa_core::ir::ExprNode;
use rupa_core::sem::LikeError;
use rupa_core::{DslError, Expr, SqlType, Value};
use rupa_dsl_std::{ilike, json_contains, json_has_key, lower, upper};
use serde_json::json;

mod common;

use common::col;

#[test]
fn evals() {
    let e = ilike(col::<String>("email"), "x");
    let c = json_contains(col::<serde_json::Value>("p"), json!({}));
    let k = json_has_key(col::<serde_json::Value>("p"), "a");

    assert_eq!(
        eval_node(
            &e,
            &[Value::Text("Ada@X".into()), Value::Text("%@x".into())]
        )
        .expect("the evaluation succeeds"),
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
        .expect("the evaluation succeeds"),
        Value::Null(rupa_core::SqlType::Bool)
    );

    assert_eq!(
        eval_node(
            &c,
            &[
                Value::Json(json!({"a": [1, 2]})),
                Value::Json(json!({"a": [2]}))
            ]
        )
        .expect("the evaluation succeeds"),
        Value::Bool(true)
    );

    assert_eq!(
        eval_node(
            &k,
            &[Value::Json(json!({"a": null})), Value::Text("a".into())]
        )
        .expect("the evaluation succeeds"),
        Value::Bool(true)
    );
    assert_eq!(
        eval_node(&k, &[Value::Json(json!([1])), Value::Text("a".into())])
            .expect("the evaluation succeeds"),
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
