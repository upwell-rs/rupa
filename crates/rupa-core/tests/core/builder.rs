//! What the builder makes of a query: its statement in the IR.

use rupa_core::Expect;
use rupa_core::ir::{BinOp, ColumnRef, ExprNode, FromClause, Statement};
use rupa_core::prelude::*;
use rupa_core::{SqlType, Value};

use super::fixtures::User;

#[test]
fn select_projects_entity_columns_in_order() {
    let q = select::<User>().all();
    let Statement::Select(s) = q.statement() else {
        panic!()
    };
    assert_eq!(s.from, FromClause::Table(User::TABLE));
    let names: Vec<_> = s
        .projection
        .iter()
        .map(|c| match c {
            ExprNode::Column(c) => c.name,
            other => panic!("expected a column, got {other:?}"),
        })
        .collect();
    assert_eq!(
        names,
        [
            "id",
            "email",
            "nickname",
            "active",
            "created",
            "prefs",
            "old_prefs"
        ]
    );
    assert_eq!(q.expect(), Expect::Many);
}

#[test]
fn repeated_filters_are_anded_and_values_become_params() {
    let q = select::<User>()
        .filter(User::EMAIL.eq("a@b.c"))
        .filter(User::ACTIVE.eq(true))
        .one();
    let Statement::Select(s) = q.statement() else {
        panic!()
    };
    let expected = ExprNode::Binary(
        BinOp::And,
        Box::new(ExprNode::Binary(
            BinOp::Eq,
            Box::new(ExprNode::Column(
                ColumnRef::new("email").in_table(User::TABLE),
            )),
            Box::new(ExprNode::Value(Value::Text("a@b.c".into()))),
        )),
        Box::new(ExprNode::Binary(
            BinOp::Eq,
            Box::new(ExprNode::Column(
                ColumnRef::new("active").in_table(User::TABLE),
            )),
            Box::new(ExprNode::Value(Value::Bool(true))),
        )),
    );
    assert_eq!(s.filter.as_ref(), Some(&expected));
    assert_eq!(q.expect(), Expect::ExactlyOne);
}

#[test]
fn nullable_columns_compare_against_base_values() {
    // `nickname: Option<String>` compares with `&str`, and with another String column.
    let _ = User::NICKNAME.eq("x");
    let _ = User::NICKNAME.eq(User::EMAIL);
    let _ = User::PREFS.path("theme").text().eq("dark");
}

#[test]
fn exists_drops_ordering_and_paging() {
    let q = select::<User>().order_by(User::ID.asc()).limit(1).exists();
    let Statement::Exists(s) = q.statement() else {
        panic!()
    };
    assert!(s.order_by.is_empty() && s.limit.is_none());
    assert_eq!(q.expect(), Expect::Exists);
}

#[test]
fn insert_encodes_entity_as_stored() {
    let q = insert::<User>().values(&User::sample()).affected();
    let Statement::Insert(i) = q.statement() else {
        panic!()
    };
    let row = &i.rows[0];
    assert_eq!(row[2], ExprNode::Value(Value::Null(SqlType::Text)));
    assert_eq!(
        row[5],
        ExprNode::Value(Value::Json(
            serde_json::json!({"theme": "dark", "beta": true})
        ))
    );
    assert_eq!(
        row[6],
        ExprNode::Value(Value::Null(SqlType::Json)),
        "None JSON is SQL NULL"
    );
}

#[test]
fn hand_written_json_handles_encode_and_filter() {
    assert_eq!(User::OLD_PREFS.encode(&None), Value::Null(SqlType::Json));
    let _ = select::<User>()
        .filter(User::EMAIL.eq("x"))
        .filter(User::PREFS.path("beta").cast::<bool>().eq(true));
}
