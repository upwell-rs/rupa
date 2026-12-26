use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::builder::raw;
use crate::dialect::DialectId;
use crate::expr::IntoExpr;
use crate::ir::{Binding, ExprNode, RawPart, Slot, Statement, UnboundSlot};
use crate::query::Query;
use crate::value::{SqlType, Value, ValueRef};
use crate::varchar::VarChar;

static BUILDS: AtomicUsize = AtomicUsize::new(0);

fn by_id() -> Query<u64> {
    BUILDS.fetch_add(1, Ordering::Relaxed);

    raw()
        .sql("DELETE FROM users WHERE id = ")
        .bind_param::<i64, _>(Placeholder::<i64>::new(0))
        .sql(" AND name = ")
        .bind_param::<String, _>(Placeholder::<&str>::new(1))
        .affected()
}

fn constant() -> Query<u64> {
    raw().sql("DELETE FROM users").affected()
}

static BY_ID: StaticQuery<u64> = StaticQuery::new(by_id);
static CONSTANT: StaticQuery<u64> = StaticQuery::new(constant);

fn prepared(bindings: Vec<Binding>) -> Prepared {
    Prepared::new("?", bindings)
}

#[test]
fn only_text_marked_as_fixed_is_reported() {
    let unmarked = prepared(vec![]);

    let marked = prepared(vec![]).fixed_text();

    assert_eq!(unmarked.reported(), None);
    assert_eq!(marked.reported(), Some("?"));
}

#[test]
fn a_static_query_is_built_once() {
    let first = std::ptr::from_ref(BY_ID.query());
    let builds = BUILDS.load(Ordering::Relaxed);

    let second = std::ptr::from_ref(BY_ID.query());

    assert_eq!(first, second);
    assert_eq!(BUILDS.load(Ordering::Relaxed), builds);
    assert_eq!(BY_ID.query().statement().slot_count(), 2);
}

#[test]
fn each_static_query_has_its_own_id() {
    assert_eq!(BY_ID.id(), BY_ID.id());
    assert_ne!(BY_ID.id(), CONSTANT.id());
    assert_eq!(BY_ID.bind(&[]).id(), BY_ID.id());
}

#[test]
fn each_dialect_renders_once() {
    let renders = AtomicUsize::new(0);
    let render = |statement: &Statement| {
        renders.fetch_add(1, Ordering::Relaxed);

        Ok::<_, UnboundSlot>(Prepared::new(
            format!("{} slots", statement.slot_count()),
            vec![Binding::Slot(Slot(0)), Binding::Slot(Slot(1))],
        ))
    };
    let values = [ValueRef::I64(1), ValueRef::Text("ada")];

    let sqlite = CONSTANT
        .prepared(DialectId::Sqlite, render)
        .expect("renders")
        .clone();
    let again = CONSTANT
        .bind(&values)
        .prepared(DialectId::Sqlite, render)
        .expect("rendered already");
    let postgres = CONSTANT
        .prepared(DialectId::Postgres, render)
        .expect("renders");

    assert_eq!(&sqlite, again);
    assert_eq!(postgres.sql().as_ref(), "0 slots");
    assert_eq!(renders.load(Ordering::Relaxed), 2);
}

#[test]
fn a_failed_rendering_is_not_kept() {
    static FAILS: StaticQuery<u64> = StaticQuery::new(constant);
    let unbound = UnboundSlot {
        slot: Slot(0),
        bound: 0,
    };

    let failed = FAILS.prepared(DialectId::MySql, |_| Err(unbound));
    let rendered = FAILS.prepared(DialectId::MySql, |_| Ok::<_, UnboundSlot>(prepared(vec![])));

    assert_eq!(failed, Err(unbound));
    assert!(rendered.is_ok());
}

#[test]
fn prepared_values_follow_the_placeholders() {
    let statement = prepared(vec![
        Binding::Slot(Slot(1)),
        Binding::Value(Value::Text("constant".to_owned())),
        Binding::Slot(Slot(0)),
        Binding::Slot(Slot(1)),
    ]);
    let values = [ValueRef::I64(7), ValueRef::Text("ada")];

    let bound: Vec<_> = statement
        .values(&values)
        .expect("every slot has a value")
        .collect();

    assert_eq!(
        bound,
        [
            ValueRef::Text("ada"),
            ValueRef::Text("constant"),
            ValueRef::I64(7),
            ValueRef::Text("ada"),
        ]
    );
}

#[test]
fn prepared_values_refuse_too_few_values() {
    let statement = prepared(vec![Binding::Slot(Slot(0)), Binding::Slot(Slot(2))]);

    let error = statement
        .values(&[ValueRef::I64(1), ValueRef::I64(2)])
        .err()
        .expect("slot 2 has no value");

    assert_eq!(
        error,
        UnboundSlot {
            slot: Slot(2),
            bound: 2,
        }
    );
}

#[test]
fn a_bound_call_becomes_a_statement_with_its_values() {
    let values = [ValueRef::I64(7), ValueRef::Text("ada")];

    let statement = BY_ID.bind(&values).to_statement().expect("binds");

    let Statement::Raw(raw) = statement else {
        panic!("a raw statement");
    };

    assert_eq!(raw.parts[1], RawPart::Value(Value::I64(7)));
    assert_eq!(raw.parts[3], RawPart::Value(Value::Text("ada".to_owned())));
}

#[test]
fn a_placeholder_is_its_slot() {
    let int = IntoExpr::<i64>::into_node(Placeholder::<i64>::new(3));
    let text = IntoExpr::<String>::into_node(Placeholder::<&str>::new(4));
    let bounded = crate::expr::IntoOperand::<VarChar<8>>::into_operand(Placeholder::<&str>::new(5));

    assert_eq!(int, ExprNode::Param(Slot(3)));
    assert_eq!(text, ExprNode::Param(Slot(4)));
    assert_eq!(bounded, ExprNode::Param(Slot(5)));
}

#[test]
fn arguments_bind_borrowed() {
    let name = String::from("ada");
    let bytes = vec![1_u8, 2];
    let bounded = VarChar::<8>::try_from("grace").expect("fits");
    let document = serde_json::json!({ "a": 1 });

    assert_eq!(name.bind(), ValueRef::Text("ada"));
    assert_eq!("ada".bind(), ValueRef::Text("ada"));
    assert_eq!(bytes.bind(), ValueRef::Bytes(&[1, 2]));
    assert_eq!(bytes.as_slice().bind(), ValueRef::Bytes(&[1, 2]));
    assert_eq!(bounded.bind(), ValueRef::Text("grace"));
    assert_eq!(document.bind(), ValueRef::Json(&document));
    assert_eq!(7_i32.bind(), ValueRef::I32(7));
    assert_eq!(Some(7_i64).bind(), ValueRef::I64(7));
    assert_eq!(None::<String>.bind(), ValueRef::Null(SqlType::Text));
}

#[test]
fn a_value_ref_copies_into_the_value_it_borrows() {
    let value = Value::Text("ada".to_owned());
    let owned = ValueRef::Owned(Value::I64(1));

    assert_eq!(value.as_value_ref().to_value(), value);
    assert_eq!(owned.reborrow(), ValueRef::Value(&Value::I64(1)));
    assert_eq!(ValueRef::Text("ada").to_value(), value);
    assert!(ValueRef::Null(SqlType::I64).is_null());
    assert_eq!(ValueRef::Bytes(&[1]).sql_type(), SqlType::Bytes);
}
