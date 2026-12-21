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
mod shapes;
mod values;

use std::borrow::Cow;

use rupa::VarBinary;
use rupa::core::__deps::bytes::Bytes;
use rupa::core::ir::{BinOp, ExprNode, Statement};
use rupa::core::schema::ColumnType;
use rupa::core::{SqlType, Value, ValueRef};
use rupa::prelude::*;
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
