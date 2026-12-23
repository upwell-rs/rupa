//! What `update` sets: each column's own encoding of what it is given.

use super::fixtures::{Prefs, User};
use rupa_core::ir::{ExprNode, Statement};
use rupa_core::prelude::*;
use rupa_core::{SqlType, Value};

#[test]
fn update_set_uses_column_codec() {
    let prefs = Prefs {
        theme: "light".into(),
        beta: false,
    };
    let q = update::<User>()
        .set(User::PREFS, &prefs)
        .filter(User::ID.eq(7))
        .affected();
    let Statement::Update(u) = q.statement() else {
        panic!("expected an update")
    };

    assert_eq!(
        u.set[0],
        (
            "prefs",
            ExprNode::Value(Value::Json(
                serde_json::json!({"theme": "light", "beta": false})
            ))
        )
    );
}

fn assigned(q: &Query<u64>) -> Vec<ExprNode> {
    let Statement::Update(u) = q.statement() else {
        panic!("expected an update")
    };

    u.set.iter().map(|(_, value)| value.clone()).collect()
}

#[test]
fn update_set_takes_plain_text_for_a_text_column() {
    let (owned, text): (String, &str) = ("x".to_owned(), "x");

    let q = update::<User>()
        .set(User::EMAIL, text)
        .set(User::EMAIL, &text)
        .set(User::EMAIL, &owned)
        .set(User::EMAIL, &&owned)
        .set(User::NICKNAME, text)
        .set(User::NICKNAME, &text)
        .set(User::NICKNAME, &owned)
        .set(User::NICKNAME, &&owned)
        .set(User::NICKNAME, &Some(owned))
        .set(User::NICKNAME, &Some("x".into()))
        .set(User::NICKNAME, &None)
        .filter(User::ID.eq(7))
        .affected();
    let mut expected = vec![ExprNode::Value(Value::Text("x".into())); 10];
    expected.push(ExprNode::Value(Value::Null(SqlType::Text)));

    assert_eq!(assigned(&q), expected);
}
