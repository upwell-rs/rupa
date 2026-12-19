//! Tests of the `ci_eq` evaluation.

use rupa::core::SqlType;
use rupa::core::ir::ExprNode;

use super::*;

fn call(args: &[Value]) -> Result<Value, DslError> {
    let e = ci_eq(Expr::<String>::constant("a".into()), "b");

    match e.node() {
        ExprNode::Dsl(call) => (call.def.eval.expect("has eval"))(args),
        _ => unreachable!("a function call is a DSL node"),
    }
}

fn text(s: &str) -> Value {
    Value::Text(s.into())
}

#[test]
fn ci_eq_compares_ignoring_case_and_is_null_for_null() {
    assert_eq!(
        call(&[text("Ab"), text("aB")]).expect("the function evaluates"),
        Value::Bool(true)
    );
    assert_eq!(
        call(&[text("a"), text("b")]).expect("the function evaluates"),
        Value::Bool(false)
    );
    assert_eq!(
        call(&[Value::Null(SqlType::Text), text("b")]).expect("the function evaluates"),
        Value::Null(SqlType::Bool)
    );
}

#[test]
fn ci_eq_names_the_argument_with_the_wrong_type() {
    let first = call(&[Value::I64(1), text("b")]).expect_err("wrong first");
    let second = call(&[text("a"), Value::I64(1)]).expect_err("wrong second");

    assert!(matches!(
        first,
        DslError::Argument {
            function: "ci_eq",
            index: 0,
            expected: SqlType::Text,
            got: SqlType::I64,
        }
    ));
    assert!(matches!(
        second,
        DslError::Argument {
            function: "ci_eq",
            index: 1,
            expected: SqlType::Text,
            got: SqlType::I64,
        }
    ));
}

#[test]
fn ci_eq_with_the_wrong_count_is_an_arity_error() {
    for args in [
        vec![],
        vec![text("a")],
        vec![text("a"), text("b"), text("c")],
    ] {
        let got = args.len();

        let error = call(&args).expect_err("wrong count");

        assert!(
            matches!(error, DslError::Arity { function: "ci_eq", expected: 2, got: n } if n == got),
            "{error:?}"
        );
    }
}
