//! Every form of a byte value, given to a `Vec<u8>` field and to a `Bytes`
//! field: in the fields of write shapes and filters, in shapes converted from
//! an entity, as ids and as repository arguments, in `set` and in comparisons.
//! `&Vec<u8>` is one of the forms, so its lint is off.

#![allow(clippy::ptr_arg, dead_code)]

#[path = "../support/watched.rs"]
mod watched;

mod bounded;
mod json;
mod patches;
mod repository;
mod shapes;
mod values;

use std::borrow::Cow;

use rupa::core::__deps::bytes::Bytes;
use rupa::core::ir::{BinOp, ExprNode, Statement};
use rupa::core::schema::ColumnType;
use rupa::core::{SqlType, Value, ValueRef};
use rupa::prelude::*;
use rupa::{CanInsert, Insertable, VarBinary};
use rupa_driver_memory::MemoryDb;

/// The bytes every shape below writes.
const BODY: [u8; 3] = [1, 0, 255];

fn body() -> Value {
    Value::Bytes(BODY.to_vec().into())
}

/// The value the right side of a comparison binds.
fn operand(node: ExprNode) -> Option<Value> {
    match node {
        ExprNode::Binary(BinOp::Eq, _, right) => match *right {
            ExprNode::Value(value) => Some(value),
            _ => None,
        },
        _ => None,
    }
}

/// Where the bytes `value` holds start, if it holds bytes.
fn address(value: &ValueRef<'_>) -> Option<*const u8> {
    match value {
        ValueRef::Bytes(bytes) => Some(bytes.as_ptr()),
        _ => None,
    }
}

/// The nodes a tree of `And`s joins, in their order.
fn leaves(condition: ExprNode) -> Vec<ExprNode> {
    match condition {
        ExprNode::Binary(BinOp::And, left, right) => {
            let mut found = leaves(*left);

            found.extend(leaves(*right));

            found
        }
        other => vec![other],
    }
}

/// A database holding `rows`.
fn holding<E: Entity + CanInsert + Insertable<E>>(rows: &[E]) -> MemoryDb {
    let mut db = MemoryDb::new();

    db.register::<E>();
    insert::<E>()
        .values(rows)
        .affected()
        .execute(&db)
        .expect("inserts");

    db
}
