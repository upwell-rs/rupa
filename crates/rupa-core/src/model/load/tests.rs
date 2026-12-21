use std::collections::HashSet;

use super::field::{chunk_len, chunk_select, params};
use super::key::Key;
use super::*;
use crate::column::{ColumnMeta, StorageKind};
use crate::custom::CustomType;
use crate::dialect::DialectId;
use crate::ir::{FromClause, TableRef};
use crate::join::{key_relation_on, relation_on};
use crate::value::{SqlType, Value};

fn column(source: u16, name: &'static str) -> ExprNode {
    ExprNode::Column(ColumnRef::of(SourceId(source), name))
}

fn eq(a: ExprNode, b: ExprNode) -> ExprNode {
    ExprNode::Binary(BinOp::Eq, Box::new(a), Box::new(b))
}

fn children(filter: Option<ExprNode>) -> Select {
    Select {
        from: FromClause::Table(TableRef::new("posts")),
        projection: vec![column(0, "id")],
        filter,
        group_by: Vec::new(),
        having: None,
        order_by: Vec::new(),
        limit: None,
        offset: None,
    }
}

fn filter_of(statement: &Statement) -> &ExprNode {
    let Statement::Select(select) = statement else {
        panic!("a chunk is a select, not {statement:?}");
    };

    select.filter.as_ref().expect("a chunk filters by its keys")
}

#[test]
fn link_pairs_put_the_parent_first_whichever_side_it_is_on() {
    let cases = [
        (
            eq(column(1, "user_id"), column(0, "id")),
            vec![("id", "user_id")],
        ),
        (
            eq(column(0, "id"), column(1, "user_id")),
            vec![("id", "user_id")],
        ),
        (
            ExprNode::Binary(
                BinOp::And,
                Box::new(eq(column(1, "stack"), column(0, "s"))),
                Box::new(eq(column(0, "k"), column(1, "key"))),
            ),
            vec![("s", "stack"), ("k", "key")],
        ),
    ];

    for (on, expected) in cases {
        let mut pairs = Vec::new();

        link_pairs(&on, &mut pairs);

        assert_eq!(pairs, expected, "{on:?}");
    }
}

static KIND: CustomType = CustomType::enumeration(&["a", "b"]);

#[test]
fn link_pairs_see_through_the_type_of_an_enum_foreign_key() {
    let columns = [ColumnMeta::new(
        "kind",
        "kind",
        StorageKind::Scalar,
        SqlType::Custom(&KIND),
        false,
    )];
    let fk = ColumnRef::of(SourceId(1), "kind");
    let single = relation_on(fk, &columns, SourceId(0), &["code"]);
    let composite = key_relation_on(SourceId(1), &["kind"], &columns, SourceId(0), &["code"]);

    for on in [single, composite] {
        let mut pairs = Vec::new();

        link_pairs(&on, &mut pairs);

        assert_eq!(pairs, vec![("code", "kind")], "{on:?}");
    }
}

#[test]
fn keys_match_across_integer_widths_and_never_on_null() {
    let wide = Key(vec![Value::I64(7), Value::Text("a".to_owned())]);
    let narrow = Key(vec![Value::I32(7), Value::Text("a".to_owned())]);
    let other = Key(vec![Value::I64(8), Value::Text("a".to_owned())]);
    let mut set = HashSet::new();

    set.insert(wide);

    assert!(set.contains(&narrow));
    assert!(!set.contains(&other));
    assert!(Key::has_null(&[
        Value::I64(1),
        Value::Null(crate::value::SqlType::I64)
    ]));
    assert!(!Key::has_null(&[Value::I64(1)]));
}

#[test]
fn a_chunk_filters_by_in_or_by_a_row_value_in_after_the_declared_filter() {
    let declared = eq(
        column(0, "title"),
        ExprNode::Value(Value::Text("x".to_owned())),
    );
    let keys = [Key(vec![Value::I64(1)]), Key(vec![Value::I64(2)])];
    let pairs = [Key(vec![Value::I64(1), Value::I64(2)])];

    let single = chunk_select(&children(None), &[("id", "user_id")], keys.into_iter());
    let composite = chunk_select(
        &children(Some(declared.clone())),
        &[("s", "stack"), ("k", "key")],
        pairs.into_iter(),
    );

    assert_eq!(
        filter_of(&single),
        &ExprNode::In {
            expr: Box::new(column(0, "user_id")),
            list: vec![
                ExprNode::Value(Value::I64(1)),
                ExprNode::Value(Value::I64(2))
            ],
            negated: false,
        }
    );
    assert_eq!(
        filter_of(&composite),
        &ExprNode::Binary(
            BinOp::And,
            Box::new(declared),
            Box::new(ExprNode::RowIn {
                left: vec![column(0, "stack"), column(0, "key")],
                rows: vec![vec![
                    ExprNode::Value(Value::I64(1)),
                    ExprNode::Value(Value::I64(2))
                ]],
            }),
        )
    );
}

#[test]
fn chunks_stay_under_the_dialects_limit_beside_the_other_parameters() {
    let filtered = children(Some(eq(
        column(0, "title"),
        ExprNode::Value(Value::Text("x".to_owned())),
    )));
    let limit = DialectId::MIN_MAX_PARAMS;
    let dialects = [
        DialectId::Postgres,
        DialectId::MySql,
        DialectId::Sqlite,
        DialectId::Memory,
    ];

    assert_eq!(params(&children(None)), 0);
    assert_eq!(params(&filtered), 1);
    assert_eq!(chunk_len(limit, 0, 1), limit);
    assert_eq!(chunk_len(limit, 1, 1), limit - 1);
    assert_eq!(chunk_len(limit, 1, 2), (limit - 1) / 2);
    assert_eq!(chunk_len(limit, limit + 5, 1), 1);
    assert_eq!(
        chunk_len(DialectId::Postgres.max_params(), 1, 1),
        65_534,
        "a known dialect's own limit"
    );
    assert!(dialects.iter().all(|dialect| dialect.max_params() >= limit));
    assert_eq!(
        dialects.map(DialectId::max_params).into_iter().min(),
        Some(limit)
    );
}

#[test]
fn one_child_is_some_none_is_none_and_two_are_refused() {
    assert_eq!(one_child::<i32>(vec![]).expect("none"), None);
    assert_eq!(one_child(vec![1]).expect("one"), Some(1));
    assert!(matches!(
        one_child(vec![1, 2]),
        Err(ResultError::Load(LoadError::TooManyChildren))
    ));
}
