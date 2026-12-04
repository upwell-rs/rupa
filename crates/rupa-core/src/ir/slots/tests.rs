use super::*;
use crate::ir::{BinOp, ColumnRef, Delete, RawSql, TableRef};

fn slot(n: u16) -> ExprNode {
    ExprNode::Param(Slot(n))
}

fn eq(column: &'static str, value: ExprNode) -> ExprNode {
    ExprNode::Binary(
        BinOp::Eq,
        Box::new(ExprNode::Column(ColumnRef::new(column))),
        Box::new(value),
    )
}

fn delete_where(filter: ExprNode) -> Statement {
    Statement::Delete(Delete {
        table: TableRef::new("users"),
        filter: Some(filter),
    })
}

fn raw(parts: Vec<RawPart>) -> Statement {
    Statement::Raw(RawSql { parts })
}

#[test]
fn slot_count_is_one_past_the_highest_slot() {
    let nested = ExprNode::Binary(
        BinOp::And,
        Box::new(eq("a", slot(0))),
        Box::new(eq("b", slot(2))),
    );
    let none = delete_where(eq("a", ExprNode::Value(Value::I64(1))));
    let raw_slots = raw(vec![RawPart::Sql("SELECT "), RawPart::Param(Slot(1))]);

    assert_eq!(delete_where(nested).slot_count(), 3);
    assert_eq!(none.slot_count(), 0);
    assert_eq!(raw_slots.slot_count(), 2);
}

#[test]
fn binding_slots_puts_each_value_in_place_of_its_slot() {
    let statement = delete_where(ExprNode::Binary(
        BinOp::Or,
        Box::new(eq("name", slot(1))),
        Box::new(eq("id", slot(0))),
    ));
    let values = [ValueRef::I64(7), ValueRef::Text("ada")];
    let expected = delete_where(ExprNode::Binary(
        BinOp::Or,
        Box::new(eq("name", ExprNode::Value(Value::Text("ada".to_owned())))),
        Box::new(eq("id", ExprNode::Value(Value::I64(7)))),
    ));

    let bound = statement
        .bind_slots(&values)
        .expect("every slot has a value");

    assert_eq!(bound, expected);
    assert_eq!(bound.slot_count(), 0);
}

#[test]
fn binding_slots_reaches_raw_parts() {
    let statement = raw(vec![RawPart::Sql("SELECT "), RawPart::Param(Slot(0))]);

    let bound = statement
        .bind_slots(&[ValueRef::Bool(true)])
        .expect("the slot has a value");

    assert_eq!(
        bound,
        raw(vec![
            RawPart::Sql("SELECT "),
            RawPart::Value(Value::Bool(true))
        ])
    );
}

#[test]
fn binding_too_few_values_names_the_first_unbound_slot() {
    let statement = delete_where(eq("id", slot(1)));

    let error = statement
        .bind_slots(&[ValueRef::I64(1)])
        .expect_err("slot 1 has no value");

    assert_eq!(
        error,
        UnboundSlot {
            slot: Slot(1),
            bound: 1,
        }
    );
}

#[test]
fn a_binding_borrows_the_call_value_or_its_own() {
    let own = Binding::Value(Value::Text("constant".to_owned()));
    let call = Binding::Slot(Slot(0));
    let values = [ValueRef::Text("argument")];

    assert_eq!(own.bind(&values), Ok(ValueRef::Text("constant")));
    assert_eq!(call.bind(&values), Ok(ValueRef::Text("argument")));
    assert_eq!(
        call.bind(&[]),
        Err(UnboundSlot {
            slot: Slot(0),
            bound: 0,
        })
    );
}
